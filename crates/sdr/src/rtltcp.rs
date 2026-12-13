//! Client for the operator's own `rtl_tcp` server, which streams 8-bit IQ
//! from an RTL-SDR. The protocol is a 12-byte greeting, then samples one way
//! and 5-byte commands the other. It can only tune and set the receiver.
//! The bias tee command is deliberately not offered: it powers hardware.

use crate::{IqFormat, IqSource, Read, SdrError, SourceInfo};
use rustfft::num_complex::Complex32;
use std::{
    io::{Read as _, Write},
    net::{Shutdown, TcpStream, ToSocketAddrs},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{sync_channel, Receiver, TryRecvError, TrySendError},
        Arc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(5);
/// Blocks held for a slow consumer before samples are dropped.
const QUEUE: usize = 256;

#[derive(Debug, Clone, PartialEq)]
pub struct RtlTcpConfig {
    pub center_hz: f64,
    /// 225001..=300000 or 900001..=3200000.
    pub sample_rate: u32,
    /// `None` is the tuner's automatic gain.
    pub gain_db: Option<f64>,
    pub ppm: i32,
    /// 0 off, 1 I branch, 2 Q branch. Some dongles need this for HF.
    pub direct_sampling: u32,
}

/// From the server's greeting.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tuner {
    pub kind: u32,
    pub gain_steps: u32,
}

struct Chunk {
    data: Vec<u8>,
    lost_before: u64,
}

pub struct RtlTcp {
    stream: TcpStream,
    chunks: Receiver<Result<Chunk, String>>,
    pending: Vec<u8>,
    used: usize,
    lost_before: u64,
    lost_total: Arc<AtomicU64>,
    retuned: bool,
    last_data: Instant,
    reader: Option<JoinHandle<()>>,
    tuner: Tuner,
    config: RtlTcpConfig,
}

fn net(e: impl std::fmt::Display) -> SdrError {
    SdrError::Network(e.to_string())
}

fn frequency(hz: f64) -> Result<u32, SdrError> {
    if (0.0..=f64::from(u32::MAX)).contains(&hz) {
        Ok(hz.round() as u32)
    } else {
        Err(SdrError::OutOfRange(format!("frequency {hz} Hz")))
    }
}

impl RtlTcp {
    /// `address` is `host:port`, as configured by the operator.
    pub fn connect(address: &str, config: RtlTcpConfig) -> Result<Self, SdrError> {
        let rate = config.sample_rate;
        if !((225_001..=300_000).contains(&rate) || (900_001..=3_200_000).contains(&rate)) {
            return Err(SdrError::OutOfRange(format!("RTL-SDR cannot sample at {rate} Hz")));
        }
        let center = frequency(config.center_hz)?;
        if config.direct_sampling > 2 {
            return Err(SdrError::OutOfRange("direct sampling mode".into()));
        }
        let addr = address.to_socket_addrs().map_err(net)?.next().ok_or_else(|| net("address not found"))?;
        let mut stream = TcpStream::connect_timeout(&addr, TIMEOUT).map_err(net)?;
        stream.set_read_timeout(Some(TIMEOUT)).map_err(net)?;
        stream.set_write_timeout(Some(TIMEOUT)).map_err(net)?;
        let mut hello = [0u8; 12];
        stream.read_exact(&mut hello).map_err(net)?;
        if &hello[..4] != b"RTL0" {
            return Err(net("that is not an rtl_tcp server"));
        }
        let word = |i: usize| u32::from_be_bytes([hello[i], hello[i + 1], hello[i + 2], hello[i + 3]]);
        let tuner = Tuner { kind: word(4), gain_steps: word(8) };

        let (send, chunks) = sync_channel(QUEUE);
        let lost_total = Arc::new(AtomicU64::new(0));
        let lost = lost_total.clone();
        let mut input = stream.try_clone().map_err(net)?;
        let reader = std::thread::Builder::new()
            .name("rtl-tcp".into())
            .spawn(move || {
                let mut buf = vec![0u8; 16_384];
                // An odd byte is carried so I and Q never change places.
                let mut held = 0;
                let mut dropped = 0u64;
                loop {
                    let n = match input.read(&mut buf[held..]) {
                        Ok(0) => {
                            let _ = send.send(Err("the server closed the connection".into()));
                            return;
                        }
                        Ok(n) => held + n,
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(e) => {
                            let _ = send.send(Err(format!("no data from the server: {e}")));
                            return;
                        }
                    };
                    let whole = n & !1;
                    if whole > 0 {
                        let chunk = Chunk { data: buf[..whole].to_vec(), lost_before: dropped };
                        match send.try_send(Ok(chunk)) {
                            Ok(()) => dropped = 0,
                            Err(TrySendError::Full(_)) => {
                                dropped += whole as u64 / 2;
                                lost.fetch_add(whole as u64 / 2, Ordering::Relaxed);
                            }
                            Err(TrySendError::Disconnected(_)) => return,
                        }
                    }
                    held = n - whole;
                    if held == 1 {
                        buf[0] = buf[n - 1];
                    }
                }
            })
            .map_err(net)?;

        let mut client = Self {
            stream,
            chunks,
            pending: Vec::new(),
            used: 0,
            lost_before: 0,
            lost_total,
            retuned: false,
            last_data: Instant::now(),
            reader: Some(reader),
            tuner,
            config,
        };
        client.command(0x02, rate)?;
        client.command(0x05, client.config.ppm as u32)?;
        client.command(0x09, client.config.direct_sampling)?;
        client.command(0x01, center)?;
        client.set_gain(client.config.gain_db)?;
        Ok(client)
    }

    fn command(&mut self, code: u8, value: u32) -> Result<(), SdrError> {
        let mut out = [code, 0, 0, 0, 0];
        out[1..].copy_from_slice(&value.to_be_bytes());
        self.stream.write_all(&out).map_err(net)
    }

    pub fn set_gain(&mut self, gain_db: Option<f64>) -> Result<(), SdrError> {
        match gain_db {
            Some(db) if !(-10.0..=60.0).contains(&db) => {
                return Err(SdrError::OutOfRange(format!("gain {db} dB")))
            }
            Some(db) => {
                self.command(0x03, 1)?;
                // Tenths of a decibel.
                self.command(0x04, (db * 10.0).round() as i32 as u32)?;
            }
            None => self.command(0x03, 0)?,
        }
        self.config.gain_db = gain_db;
        Ok(())
    }

    pub fn config(&self) -> &RtlTcpConfig {
        &self.config
    }

    pub fn tuner(&self) -> Tuner {
        self.tuner
    }

    /// Samples dropped here because they were not read fast enough.
    pub fn lost(&self) -> u64 {
        self.lost_total.load(Ordering::Relaxed)
    }

    /// Time since samples last arrived.
    pub fn quiet_for(&self) -> Duration {
        self.last_data.elapsed()
    }
}

impl IqSource for RtlTcp {
    fn info(&self) -> SourceInfo {
        SourceInfo {
            sample_rate: f64::from(self.config.sample_rate),
            center_hz: Some(self.config.center_hz),
            live: true,
        }
    }

    fn read(&mut self, out: &mut Vec<Complex32>, max: usize) -> Result<Read, SdrError> {
        let mut read = Read { center_hz: Some(self.config.center_hz), ..Read::default() };
        while read.samples < max {
            if self.used >= self.pending.len() {
                match self.chunks.try_recv() {
                    Ok(Ok(chunk)) => {
                        self.pending = chunk.data;
                        self.used = 0;
                        self.lost_before = chunk.lost_before;
                        self.last_data = Instant::now();
                    }
                    Ok(Err(_)) | Err(TryRecvError::Disconnected) if read.samples > 0 => break,
                    Ok(Err(message)) => return Err(net(message)),
                    Err(TryRecvError::Disconnected) => return Err(net("disconnected")),
                    Err(TryRecvError::Empty) => break,
                }
            }
            if self.lost_before > 0 {
                // A gap starts its own read.
                if read.samples > 0 {
                    break;
                }
                read.lost_before = std::mem::take(&mut self.lost_before);
            }
            let take = ((max - read.samples) * 2).min(self.pending.len() - self.used);
            IqFormat::Cu8.decode(&self.pending[self.used..self.used + take], out);
            self.used += take;
            read.samples += take / 2;
        }
        if read.samples > 0 {
            read.discontinuity = read.lost_before > 0 || std::mem::take(&mut self.retuned);
        }
        Ok(read)
    }

    /// Samples already in flight from the old frequency may follow.
    fn tune(&mut self, center_hz: f64) -> Result<(), SdrError> {
        self.command(0x01, frequency(center_hz)?)?;
        self.config.center_hz = center_hz.round();
        self.retuned = true;
        Ok(())
    }
}

impl Drop for RtlTcp {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both);
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}
