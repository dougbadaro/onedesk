use std::io::{self, Read};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use onedesk::protocol;

const MAX_IN_FLIGHT: usize = 2;

#[derive(Clone, Copy)]
pub(super) struct SentFrame {
    pub sequence: u32,
    pub captured: Instant,
    pub preparation: Duration,
}

pub(super) struct Acknowledged {
    pub frame: SentFrame,
    pub elapsed: Duration,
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
    initial_confirmed: bool,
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
            initial_confirmed: false,
        }
    }

    pub(super) fn feedback(&mut self, feedback: Feedback) -> io::Result<Option<Acknowledged>> {
        match feedback {
            Feedback::Frame(frame) => {
                self.track(frame)?;
                Ok(None)
            }
            Feedback::BeforeCapture => {
                // Confirm the first frame before filling the window. Then allow one
                // additional frame while the receiver is displaying the previous one.
                let limit = if self.initial_confirmed {
                    MAX_IN_FLIGHT
                } else {
                    1
                };
                if self.pending >= limit {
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
                })?;
                self.wait().map(|_| None)
            }
        }
    }

    fn track(&mut self, frame: SentFrame) -> io::Result<()> {
        self.sent.send(frame).map_err(|_| closed())?;
        self.pending += 1;
        Ok(())
    }

    fn wait(&mut self) -> io::Result<Acknowledged> {
        let result = self.received.recv().map_err(|_| closed())?;
        self.confirm(result)
    }

    fn confirm(&mut self, result: io::Result<Acknowledged>) -> io::Result<Acknowledged> {
        let ack = result?;
        self.pending -= 1;
        self.initial_confirmed = true;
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
