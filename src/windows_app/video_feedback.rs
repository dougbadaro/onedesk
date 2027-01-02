use std::io::{self, Read};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use onedesk::protocol;

const MAX_IN_FLIGHT: usize = 3;

#[derive(Clone, Copy)]
pub(super) struct SentFrame {
    pub sequence: u32,
    pub captured: Instant,
    pub preparation: Duration,
    pub bytes: usize,
    pub capture_time: Duration,
    pub queue: Duration,
    pub write_time: Duration,
    pub backend: u32,
}

pub(super) struct Acknowledged {
    pub frame: SentFrame,
    pub elapsed: Duration,
    pub path_rtt: Option<Duration>,
}

pub(super) enum Feedback {
    BeforeCapture,
    Frame(SentFrame),
    CaptureError,
}

pub(super) fn synchronous(
    reader: &mut impl Read,
    feedback: Feedback,
) -> io::Result<Option<Acknowledged>> {
    match feedback {
        Feedback::BeforeCapture => Ok(None),
        Feedback::Frame(frame) => {
            protocol::read_ack(reader, frame.sequence)?;
            Ok(Some(Acknowledged {
                frame,
                path_rtt: None,
                elapsed: frame.captured.elapsed(),
            }))
        }
        Feedback::CaptureError => protocol::read_ack(reader, 0).map(|()| None),
    }
}

pub(super) struct Pipeline {
    sent: SyncSender<SentFrame>,
    received: Receiver<io::Result<Acknowledged>>,
    pending: usize,
    limit: usize,
    pub(super) rtt: Option<Duration>,
    pub(super) byte_limit: usize,
    pub(super) inflight: usize,
    waiting: std::collections::VecDeque<Instant>,
    last_payload: usize,
}

impl Pipeline {
    pub(super) fn new(mut reader: impl Read + Send + 'static) -> Self {
        let (sent, tasks) = mpsc::sync_channel::<SentFrame>(MAX_IN_FLIGHT);
        let (response, received) = mpsc::sync_channel(MAX_IN_FLIGHT);
        thread::spawn(move || {
            while let Ok(frame) = tasks.recv() {
                let result =
                    protocol::read_ack(&mut reader, frame.sequence).map(|()| Acknowledged {
                        frame,
                        path_rtt: None,
                        elapsed: frame.captured.elapsed(),
                    });
                let failed = result.is_err();
                if response.send(result).is_err() || failed {
                    return;
                }
            }
        });
        Self {
            sent,
            received,
            pending: 0,
            limit: 1,
            byte_limit: 128 * 1024,
            inflight: 0,
            waiting: Default::default(),
            last_payload: 0,
            rtt: None,
        }
    }

    pub(super) fn path(&mut self, sample: Option<onedesk::internet::PathSample>) {
        self.rtt = sample.map(|s| s.rtt);
        if let Some(s) = sample {
            let bytes = if s.bandwidth > 0 {
                s.bandwidth
                    .saturating_mul(s.rtt.as_millis().min(150) as u64 + 8)
                    / 8000
            } else {
                128 * 1024
            };
            self.byte_limit = bytes.min(s.cwnd.max(8192)).clamp(8192, 512 * 1024) as usize;
        }
    }
    pub(super) fn feedback(&mut self, feedback: Feedback) -> io::Result<Option<Acknowledged>> {
        match feedback {
            Feedback::Frame(frame) => {
                self.track(frame)?;
                if self.pending > self.limit {
                    return self.wait().map(Some);
                }
                Ok(None)
            }
            Feedback::BeforeCapture => {
                // Shrink by one slot per acknowledgement. A received delta must never
                // be discarded, even if a later frame is already available.
                if self.blocked() {
                    return self.wait().map(Some);
                }
                match self.received.try_recv() {
                    Ok(result) => self.confirm(result).map(Some),
                    Err(TryRecvError::Empty) => Ok(None),
                    Err(TryRecvError::Disconnected) => Err(closed()),
                }
            }
            Feedback::CaptureError => {
                // The zero ACK follows all already-transmitted frames.
                while self.pending != 0 {
                    self.wait()?;
                }
                self.track(SentFrame {
                    sequence: 0,
                    captured: Instant::now(),
                    preparation: Duration::ZERO,
                    bytes: 0,
                    capture_time: Duration::ZERO,
                    queue: Duration::ZERO,
                    write_time: Duration::ZERO,
                    backend: 0,
                })?;
                self.wait().map(|_| None)
            }
        }
    }

    fn blocked(&self) -> bool {
        self.pending >= self.limit
            // Reserve space for the next update before encoding. If the last
            // drag packet nearly filled the route window, coalesce at capture
            // instead of stacking another large reliable delta behind it.
            || (self.pending!=0 && self.inflight.saturating_add(self.last_payload)>=self.byte_limit)
            || self.waiting.front().is_some_and(|t| {
                t.elapsed() > self.rtt.unwrap_or_default() + Duration::from_millis(16)
            })
    }
    fn track(&mut self, frame: SentFrame) -> io::Result<()> {
        self.last_payload = frame.bytes;
        self.inflight += frame.bytes;
        self.waiting.push_back(frame.captured);
        self.sent.send(frame).map_err(|_| closed())?;
        self.pending += 1;
        Ok(())
    }

    fn wait(&mut self) -> io::Result<Acknowledged> {
        let result = self.received.recv().map_err(|_| closed())?;
        self.confirm(result)
    }

    fn confirm(&mut self, result: io::Result<Acknowledged>) -> io::Result<Acknowledged> {
        let mut ack = result?;
        ack.path_rtt = self.rtt;
        self.pending -= 1;
        self.inflight = self.inflight.saturating_sub(ack.frame.bytes);
        self.waiting.pop_front();
        self.limit = match self.rtt {
            Some(rtt)
                if ack.elapsed.saturating_sub(rtt + ack.frame.preparation)
                    > Duration::from_millis(25) =>
            {
                1
            }
            Some(rtt) if rtt >= Duration::from_millis(32) => MAX_IN_FLIGHT,
            _ => 2,
        };
        Ok(ack)
    }
}

fn closed() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "Canal de confirmação encerrado")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continues_after_first_frame_and_bounds_the_in_flight_window() {
        let (mut pipeline, incoming) = controlled_reader();
        pipeline.feedback(Feedback::Frame(frame(1))).unwrap();
        incoming.send(1u32.to_be_bytes()).unwrap();
        assert_eq!(
            pipeline
                .feedback(Feedback::BeforeCapture)
                .unwrap()
                .unwrap()
                .frame
                .sequence,
            1
        );

        pipeline.feedback(Feedback::Frame(frame(2))).unwrap();
        assert!(
            pipeline
                .feedback(Feedback::BeforeCapture)
                .unwrap()
                .is_none()
        );
        pipeline.feedback(Feedback::Frame(frame(3))).unwrap();
        incoming.send(2u32.to_be_bytes()).unwrap();
        assert_eq!(
            pipeline
                .feedback(Feedback::BeforeCapture)
                .unwrap()
                .unwrap()
                .frame
                .sequence,
            2
        );
        assert_eq!(pipeline.pending, 1);
        incoming.send(3u32.to_be_bytes()).unwrap();
        incoming.send(0u32.to_be_bytes()).unwrap();
        pipeline.feedback(Feedback::CaptureError).unwrap();
        assert_eq!(pipeline.pending, 0);
    }

    #[test]
    fn budget_and_age_limit_even_one_outstanding_frame() {
        let (mut pipeline, incoming) = controlled_reader();
        pipeline.limit = 3;
        let mut f = frame(1);
        f.bytes = pipeline.byte_limit / 2 + 1;
        pipeline.track(f).unwrap();
        assert!(pipeline.blocked());
        incoming.send(1u32.to_be_bytes()).unwrap();
        pipeline.wait().unwrap();
        assert!(!pipeline.blocked());
        assert_eq!(pipeline.inflight, 0);
        let mut stale = frame(2);
        stale.captured -= Duration::from_millis(70);
        pipeline.rtt = Some(Duration::from_millis(35));
        pipeline.track(stale).unwrap();
        assert!(pipeline.blocked());
    }

    #[test]
    fn slow_receiver_reduces_the_window() {
        let (mut pipeline, _) = controlled_reader();
        pipeline.rtt = Some(Duration::from_millis(40));
        for (elapsed, limit) in [(42, 3), (90, 1)] {
            pipeline.pending = 1;
            pipeline
                .confirm(Ok(Acknowledged {
                    frame: frame(1),
                    path_rtt: None,
                    elapsed: Duration::from_millis(elapsed),
                }))
                .unwrap();
            assert_eq!(pipeline.limit, limit);
        }
    }
    #[test]
    fn rejects_out_of_order_acknowledgements() {
        let (mut pipeline, incoming) = controlled_reader();
        pipeline.feedback(Feedback::Frame(frame(1))).unwrap();
        incoming.send(2u32.to_be_bytes()).unwrap();
        assert_eq!(
            pipeline
                .feedback(Feedback::BeforeCapture)
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::InvalidData
        );
    }

    fn frame(sequence: u32) -> SentFrame {
        SentFrame {
            sequence,
            captured: Instant::now(),
            preparation: Duration::ZERO,
            bytes: 0,
            capture_time: Duration::ZERO,
            queue: Duration::ZERO,
            write_time: Duration::ZERO,
            backend: 0,
        }
    }

    fn controlled_reader() -> (Pipeline, mpsc::Sender<[u8; 4]>) {
        struct Reader(Receiver<[u8; 4]>);
        impl Read for Reader {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                let packet = self
                    .0
                    .recv_timeout(Duration::from_secs(2))
                    .map_err(io::Error::other)?;
                buffer.copy_from_slice(&packet);
                Ok(packet.len())
            }
        }
        let (sender, receiver) = mpsc::channel();
        (Pipeline::new(Reader(receiver)), sender)
    }
}
