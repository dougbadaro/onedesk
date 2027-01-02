use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use onedesk::internet::LatencyReading;
use onedesk::protocol::ReceivedFrame;

const WARMUP: usize = 3;
const COUNT: usize = 30;

#[derive(Default)]
pub(super) struct Benchmark {
    completed: usize,
    failures: usize,
    values: Vec<u128>,
    last: Option<Instant>,
}
impl Benchmark {
    pub(super) fn done(&self) -> bool {
        self.completed >= WARMUP + COUNT || self.failures >= 3
    }
    pub(super) fn ready(&self) -> bool {
        !self.done()
            && self.last.is_none_or(|t| {
                t.elapsed() >= Duration::from_millis(220 + (self.completed as u64 * 37) % 73)
            })
    }
    pub(super) fn kind(&self) -> &'static str {
        if self.completed < WARMUP {
            "warmup"
        } else {
            "auto"
        }
    }
    fn record(&mut self, s: &ControlSample) {
        self.completed += 1;
        self.last = Some(Instant::now());
        if let Some((_, us)) = s.visual
            && s.result == "visual"
        {
            self.failures = 0;
            if s.kind == "auto" {
                self.values.push(us);
            }
        } else {
            self.failures += 1;
        }
    }
    pub(super) fn progress(&self) -> String {
        if self.completed < WARMUP {
            format!("Aquecendo {}/{WARMUP}", self.completed)
        } else {
            format!("Medindo {}/{COUNT}", self.completed - WARMUP)
        }
    }
    pub(super) fn summary(&self) -> String {
        let mut values = self.values.clone();
        values.sort_unstable();
        let n = values.len();
        if n == 0 {
            return "Sem amostras válidas. Confira as versões, a conexão e a tela remota.".into();
        }
        let ms = |us: u128| us as f64 / 1000.;
        let median = (ms(values[(n - 1) / 2]) + ms(values[n / 2])) / 2.;
        let ok = values.iter().filter(|v| **v <= 20000).count();
        format!(
            "Média {:.1} ms · p50 {median:.1} · p95 {:.1} · {ok}/{n} até 20 ms · {n}/{COUNT} válidas",
            ms(values.iter().sum()) / n as f64,
            ms(values[(95 * n).div_ceil(100) - 1])
        )
    }
}

pub(super) struct Report {
    pub(super) benchmark: Option<Benchmark>,
    destination: BufWriter<File>,
    control_path: Option<PathBuf>,
    control_log: Option<BufWriter<File>>,
    trace_log: Option<BufWriter<File>>,
    started: Instant,
    last_flush: Instant,
    last_window: Option<u32>,
}

const HEADER: &str = concat!(
    "type,elapsed_ms,sequence,requested_profile,codec,route,width,height,bytes,tiles,",
    "read_decode_us,decode_us,submit_us,ack_mean_ms,ack_p50_ms,ack_p95_ms,prepare_ms,",
    "rtt_ms,window_frames,zoom_1to1,integrity,android_sdk\n"
);

pub(super) struct ControlSample {
    pub id: u32,
    pub route: u8,
    pub kind: &'static str,
    pub result: &'static str,
    pub ack_us: Option<u128>,
    pub host_us: Option<u32>,
    pub visual: Option<(u32, u128)>,
    pub viewer_queue_us: Option<u128>,
    pub host_capture_us: Option<u32>,
    pub capture_to_view_us: Option<u128>,
    pub network_uncertainty_us: Option<u128>,
    pub capture_backend: Option<u32>,
}
fn directory() -> io::Result<PathBuf> {
    let root = std::env::var_os("LOCALAPPDATA")
        .ok_or_else(|| io::Error::other("Pasta de dados do Windows indisponível"))?;
    let path = PathBuf::from(root)
        .join("OneDesk.DougBadaro-data")
        .join("diagnosticos");
    fs::create_dir_all(&path)?;
    Ok(path)
}

pub(super) fn open_directory() -> io::Result<()> {
    Command::new("explorer.exe").arg(directory()?).spawn()?;
    Ok(())
}

impl Report {
    pub(super) fn start() -> io::Result<Self> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_millis();
        let path = directory()?.join(format!(
            "OneDesk-Windows-{stamp}-{}.csv",
            std::process::id()
        ));
        let destination = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        let mut report = Self::create(destination)?;
        report.control_path = Some(path.with_extension("controle.csv"));
        Ok(report)
    }

    fn create(file: File) -> io::Result<Self> {
        let mut destination = BufWriter::new(file);
        destination.write_all(HEADER.as_bytes())?;
        destination.flush()?;
        let started = Instant::now();
        Ok(Self {
            benchmark: None,
            destination,
            control_path: None,
            control_log: None,
            trace_log: None,
            started,
            last_flush: started,
            last_window: None,
        })
    }

    pub(super) fn trace(&mut self, row: onedesk::internet::FrameTrace) -> io::Result<()> {
        if self.trace_log.is_none() {
            let base = self
                .control_path
                .as_ref()
                .ok_or_else(|| io::Error::other("Sem caminho"))?;
            let path = base.with_extension("").with_extension("pipeline.csv");
            let mut log =
                BufWriter::new(OpenOptions::new().write(true).create_new(true).open(path)?);
            writeln!(
                log,
                "sequence,backend,acquire_wait_us,frame_age_us,prepare_us,enqueue_us,bytes,pending_bytes,limit_bytes,rtt_us,cwnd_bytes,estimated_bps,sent_packets,lost_packets,congestion_events,ip_version,marker_paint_us"
            )?;
            self.trace_log = Some(log);
        }
        writeln!(
            self.trace_log.as_mut().unwrap(),
            "{}",
            row.map(|n| n.to_string()).join(",")
        )
    }
    pub(super) fn expired(&self) -> bool {
        self.started.elapsed() >= Duration::from_secs(60)
    }

    pub(super) fn frame(
        &mut self,
        frame: &ReceivedFrame,
        route: u8,
        requested_profile: u8,
        read_time: Duration,
        submit_time: Duration,
    ) -> io::Result<()> {
        let (codec, integrity) = match frame.native_tiles {
            Some(_) if frame.native_full => ("native_full", "crc32_ok"),
            Some(_) => ("native_delta", "crc32_ok"),
            None if frame.avc => ("h264", "n/a"),
            None => ("legacy", "n/a"),
        };
        let pixels = &frame.frame;
        writeln!(
            self.destination,
            "frame,{},{},{requested_profile},{codec},{route},{},{},{},{},{},{},{},,,,,,,0,{integrity},",
            self.started.elapsed().as_millis(),
            pixels.sequence,
            pixels.width,
            pixels.height,
            frame.wire_bytes,
            frame.native_tiles.map_or(-1, |value| value as isize),
            read_time.as_micros(),
            frame.decode_time.as_micros(),
            submit_time.as_micros(),
        )
    }

    pub(super) fn window(
        &mut self,
        reading: LatencyReading,
        route: u8,
        requested_profile: u8,
    ) -> io::Result<()> {
        let Some(window) = reading.window else {
            return Ok(());
        };
        if self.last_window == Some(reading.sequence)
            || (reading.sequence == 1 && window.frames == 1)
        {
            return Ok(());
        }
        self.last_window = Some(reading.sequence);
        writeln!(
            self.destination,
            "window,{},{},{requested_profile},,{route},,,,,,,,{},{},{},{},{},{},,,",
            self.started.elapsed().as_millis(),
            reading.sequence,
            reading.millis,
            window.median_millis,
            window.p95_millis,
            reading.preparation_millis.map_or(-1, i64::from),
            reading.rtt_millis.map_or(-1, i64::from),
            window.frames,
        )
    }

    pub(super) fn flush_periodically(&mut self) -> io::Result<()> {
        if self.last_flush.elapsed() >= Duration::from_secs(1) {
            self.destination.flush()?;
            if let Some(log) = &mut self.trace_log {
                log.flush()?;
            }
            if let Some(log) = &mut self.control_log {
                log.flush()?;
            }
            self.last_flush = Instant::now();
        }
        Ok(())
    }

    pub(super) fn finish(mut self) -> io::Result<()> {
        if let Some(log) = &mut self.trace_log {
            log.flush()?;
        }
        if let Some(log) = &mut self.control_log {
            log.flush()?;
        }
        self.destination.flush()
    }

    pub(super) fn control(&mut self, sample: ControlSample) -> io::Result<()> {
        if let Some(test) = &mut self.benchmark {
            test.record(&sample);
        }
        let ControlSample {
            id,
            route,
            kind,
            result,
            ack_us,
            host_us,
            visual,
            viewer_queue_us,
            host_capture_us,
            capture_to_view_us,
            network_uncertainty_us,
            capture_backend,
        } = sample;
        if self.control_log.is_none() {
            let path = self
                .control_path
                .as_ref()
                .ok_or_else(|| io::Error::other("CSV de controle indisponível"))?;
            let mut log =
                BufWriter::new(OpenOptions::new().write(true).create_new(true).open(path)?);
            writeln!(
                log,
                concat!(
                    "elapsed_ms,event_id,route,event,result,input_ack_us,host_apply_us,visual_frame,input_to_visual_us,",
                    "viewer_queue_us,host_capture_us,capture_to_view_estimate_us,half_control_rtt_us,capture_backend"
                )
            )?;
            self.control_log = Some(log);
        }
        let (frame, visible_us) = visual.unzip();
        writeln!(
            self.control_log.as_mut().unwrap(),
            "{},{id},{route},{kind},{result},{},{},{},{},{},{},{},{},{}",
            self.started.elapsed().as_millis(),
            ack_us.map_or_else(String::new, |x| x.to_string()),
            host_us.map_or_else(String::new, |x| x.to_string()),
            frame.map_or_else(String::new, |x| x.to_string()),
            visible_us.map_or_else(String::new, |x| x.to_string()),
            viewer_queue_us.map_or_else(String::new, |x| x.to_string()),
            host_capture_us.map_or_else(String::new, |x| x.to_string()),
            capture_to_view_us.map_or_else(String::new, |x| x.to_string()),
            network_uncertainty_us.map_or_else(String::new, |x| x.to_string()),
            match capture_backend {
                Some(1) => "DXGI",
                Some(2) => "GDI",
                Some(3) => "WGC",
                _ => "",
            }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use onedesk::{internet::LatencyWindow, protocol::Frame};

    #[test]
    fn benchmark_excludes_warmups_and_missing_confirmations() {
        let mut b = Benchmark::default();
        let mut s = ControlSample {
            id: 1,
            route: 1,
            kind: "warmup",
            result: "visual",
            ack_us: None,
            host_us: None,
            visual: Some((1, 999999)),
            viewer_queue_us: None,
            host_capture_us: None,
            capture_to_view_us: None,
            network_uncertainty_us: None,
            capture_backend: None,
        };
        for _ in 0..WARMUP {
            b.record(&s);
        }
        assert_eq!(b.kind(), "auto");
        s.kind = b.kind();
        s.result = "unconfirmed";
        b.record(&s);
        s.result = "visual";
        for n in 1..30 {
            s.visual = Some((1, n * 1000));
            b.record(&s);
        }
        assert!(b.done());
        assert_eq!(
            b.summary(),
            "Média 15.0 ms · p50 15.0 · p95 28.0 · 20/29 até 20 ms · 29/30 válidas"
        );
        let mut b = Benchmark::default();
        s.result = "ack_timeout";
        for _ in 0..3 {
            b.record(&s);
        }
        assert!(b.done());
        assert!(b.summary().starts_with("Sem amostras"));
    }

    #[test]
    fn control_csv_keeps_input_and_visual_timings_separate() {
        let path =
            std::env::temp_dir().join(format!("onedesk-control-schema-{}.csv", std::process::id()));
        let control_path = path.with_extension("controle.csv");
        let mut report = Report::create(File::create(&path).unwrap()).unwrap();
        report.control_path = Some(control_path.clone());
        report
            .control(ControlSample {
                id: 7,
                route: 1,
                kind: "click",
                result: "visual",
                ack_us: Some(27300),
                host_us: Some(850),
                visual: Some((23, 55000)),
                viewer_queue_us: Some(400),
                host_capture_us: Some(3000),
                capture_to_view_us: Some(38500),
                network_uncertainty_us: Some(13100),
                capture_backend: Some(1),
            })
            .unwrap();
        report.finish().unwrap();
        let file = fs::read_to_string(&control_path).unwrap();
        fs::remove_file(path).unwrap();
        fs::remove_file(control_path).unwrap();
        let rows = file
            .lines()
            .map(|line| line.split(',').collect::<Vec<_>>())
            .collect::<Vec<_>>();
        assert_eq!(rows[0].len(), rows[1].len());
        assert_eq!(
            &rows[1][1..],
            [
                "7", "1", "click", "visual", "27300", "850", "23", "55000", "400", "3000", "38500",
                "13100", "DXGI"
            ]
        );
    }

    #[test]
    fn windows_report_matches_android_csv_columns() {
        let path =
            std::env::temp_dir().join(format!("onedesk-report-schema-{}.csv", std::process::id()));
        let mut report = Report::create(File::create(&path).unwrap()).unwrap();
        report
            .frame(
                &ReceivedFrame {
                    damage: None,
                    avc: false,
                    frame: Frame {
                        desktop: (1920, 1080),
                        sequence: 2,
                        width: 1920,
                        height: 1080,
                        pixels: vec![],
                    },
                    native_tiles: Some(3),
                    native_full: false,
                    wire_bytes: 900,
                    decode_time: Duration::from_micros(200),
                },
                1,
                4,
                Duration::from_micros(400),
                Duration::from_micros(20),
            )
            .unwrap();
        let reading = LatencyReading {
            sequence: 2,
            millis: 54,
            is_mean: true,
            preparation_millis: Some(4),
            rtt_millis: Some(13),
            window: Some(LatencyWindow {
                median_millis: 50,
                p95_millis: 60,
                frames: 2,
            }),
        };
        report.window(reading, 1, 4).unwrap();
        report.window(reading, 1, 4).unwrap();
        report.finish().unwrap();
        let file = fs::read_to_string(&path).unwrap();
        fs::remove_file(path).unwrap();
        let lines: Vec<_> = file
            .lines()
            .map(|line| line.split(',').collect::<Vec<_>>())
            .collect();
        assert_eq!(lines.len(), 3);
        assert!(lines.iter().all(|line| line.len() == 22));
        assert_eq!(
            &lines[1][2..10],
            ["2", "4", "native_delta", "1", "1920", "1080", "900", "3"]
        );
        assert_eq!(&lines[2][13..19], ["54", "50", "60", "4", "13", "2"]);
    }
}
