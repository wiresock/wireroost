//! A connection whose client stops taking the answer.
//!
//! The timer for reading the headers ends a client that sends nothing. A
//! client that asks for something large and then reads nothing, or stops
//! half-way, is another matter: the answer waits in the server for as long as
//! the connection lives, and with it whatever the answer holds on to (a part
//! of a chat export, a backup copy and the one turn there is for making
//! one). `Unstalled` puts a limit on that: a write that the client's side has
//! not taken a single byte of for the given time fails, and the connection
//! is closed.
//!
//! Only a write that is under way is timed. A connection with nothing to
//! send, a `/new` or `/inbox` wait included, is not touched, and neither is a
//! slow client that keeps reading. That the socket has room again does not
//! tell such a client from a stalled one: the system says so only once a good
//! part of a buffer of several megabytes is free, which takes a slow client
//! longer than the limit. So the bytes the client's side has not confirmed
//! yet are counted several times within the limit, and whenever there are
//! fewer than before, the time starts anew.
//!
//! What is counted is what the system of the client took, not what the
//! program there has read. With its buffer full, the system takes more only
//! once the program has read a good piece of it, which at a thousand bytes a
//! second lasts minutes. So the limit has to be minutes as well.

use hyper_util::rt::TokioIo;
use std::io;
use std::os::fd::{AsRawFd, RawFd};
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::net::TcpStream;

/// A connection (`hyper`'s reading and writing) with a limit on how long a
/// write may make no progress at all.
pub struct Unstalled {
    io: TokioIo<TcpStream>,
    limit: Duration,
    /// Runs while a write is waiting for the client; `None` when no write is.
    waiting: Option<Waiting>,
}

struct Waiting {
    /// When to look next whether the client took something.
    look: Pin<Box<tokio::time::Sleep>>,
    /// When it last did, as far as is known.
    progress: tokio::time::Instant,
    /// What its side had not confirmed at the last look.
    unconfirmed: Option<libc::c_int>,
}

/// How many looks there are within the limit.
const LOOKS: u32 = 10;

/// How many of the bytes written to the socket the other side has not
/// confirmed. While a write waits nothing is added to them, so a smaller
/// number means that the client goes on reading. `None` where the system
/// does not tell: there only a write that goes through counts.
#[cfg(target_os = "linux")]
fn unconfirmed(socket: RawFd) -> Option<libc::c_int> {
    let mut bytes: libc::c_int = 0;
    // SAFETY: the descriptor is that of the open connection, and this request
    // writes one int.
    let done = unsafe { libc::ioctl(socket, libc::TIOCOUTQ, &mut bytes) };
    (done == 0).then_some(bytes)
}

#[cfg(not(target_os = "linux"))]
fn unconfirmed(_: RawFd) -> Option<libc::c_int> {
    None
}

impl Unstalled {
    pub fn new(stream: TcpStream, limit: Duration) -> Unstalled {
        Unstalled {
            io: TokioIo::new(stream),
            limit,
            waiting: None,
        }
    }

    /// Makes the end of the connection an error for the client instead of an
    /// orderly close. For an answer that was given up in the middle: in
    /// HTTP/1.0 the end of the connection is the end of the answer, so after
    /// an orderly one the client would take what it has for all of it.
    pub fn reset(self) {
        let _ = self.io.inner().set_zero_linger();
    }

    /// Passes on what a write of the connection said. A write that went
    /// through ends the wait; one that has to wait starts the time, or finds
    /// it over.
    fn timed<R>(
        &mut self,
        cx: &mut Context<'_>,
        polled: Poll<io::Result<R>>,
    ) -> Poll<io::Result<R>> {
        if polled.is_ready() {
            self.waiting = None;
            return polled;
        }
        let limit = self.limit;
        let look = || Box::pin(tokio::time::sleep(limit / LOOKS));
        let socket = self.io.inner().as_raw_fd();
        let waiting = self.waiting.get_or_insert_with(|| Waiting {
            look: look(),
            progress: tokio::time::Instant::now(),
            unconfirmed: unconfirmed(socket),
        });
        while waiting.look.as_mut().poll(cx).is_ready() {
            let now = unconfirmed(socket);
            if matches!((now, waiting.unconfirmed), (Some(now), Some(then)) if now < then) {
                waiting.progress = tokio::time::Instant::now();
            } else if waiting.progress.elapsed() >= limit {
                return Poll::Ready(Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "the client stopped reading the answer",
                )));
            }
            waiting.unconfirmed = now;
            waiting.look = look();
        }
        Poll::Pending
    }
}

/// A connection that is dropped while a write waits for the client is in the
/// middle of an answer (the server stops): the client is to see that.
impl Drop for Unstalled {
    fn drop(&mut self) {
        if self.waiting.is_some() {
            let _ = self.io.inner().set_zero_linger();
        }
    }
}

impl hyper::rt::Read for Unstalled {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: hyper::rt::ReadBufCursor<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().io).poll_read(cx, buf)
    }
}

impl hyper::rt::Write for Unstalled {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let polled = Pin::new(&mut this.io).poll_write(cx, buf);
        this.timed(cx, polled)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let polled = Pin::new(&mut this.io).poll_flush(cx);
        this.timed(cx, polled)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let polled = Pin::new(&mut this.io).poll_shutdown(cx);
        this.timed(cx, polled)
    }

    fn is_write_vectored(&self) -> bool {
        self.io.is_write_vectored()
    }

    fn poll_write_vectored(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let polled = Pin::new(&mut this.io).poll_write_vectored(cx, bufs);
        this.timed(cx, polled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hyper::rt::Write as _;
    use std::io::Read as _;
    use std::time::Instant;

    /// A connection of the server with `limit`, and the client's end of it.
    async fn pair(limit: Duration) -> (Unstalled, std::net::TcpStream) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (ours, _) = listener.accept().await.unwrap();
        (Unstalled::new(ours, limit), client)
    }

    async fn write(to: &mut Unstalled, bytes: &[u8]) -> io::Result<usize> {
        std::future::poll_fn(|cx| Pin::new(&mut *to).poll_write(cx, bytes)).await
    }

    /// A client that takes nothing: once the system has no more room for the
    /// answer, the write fails when the time is over, not before.
    #[tokio::test]
    async fn a_write_nobody_takes_fails_after_the_limit() {
        let (mut conn, _client) = pair(Duration::from_millis(300)).await;
        let chunk = vec![7; 64 * 1024];
        let mut last_progress = Instant::now();
        let failed = loop {
            match write(&mut conn, &chunk).await {
                Ok(_) => last_progress = Instant::now(),
                Err(e) => break e,
            }
        };
        assert_eq!(failed.kind(), io::ErrorKind::TimedOut);
        let stalled = last_progress.elapsed();
        assert!(
            stalled >= Duration::from_millis(280) && stalled < Duration::from_secs(5),
            "{stalled:?}"
        );
    }

    /// A client that reads slowly, with pauses shorter than the limit, gets
    /// everything: each byte it takes starts the time anew.
    #[tokio::test]
    async fn a_slow_reader_is_not_cut_off() {
        const TOTAL: usize = 24 * 1024 * 1024;
        let (mut conn, mut client) = pair(Duration::from_millis(500)).await;
        let reader = std::thread::spawn(move || {
            let (mut got, mut buf) = (0, vec![0; 1024 * 1024]);
            while got < TOTAL {
                std::thread::sleep(Duration::from_millis(40));
                match client.read(&mut buf).unwrap() {
                    0 => break,
                    n => got += n,
                }
            }
            got
        });
        let started = Instant::now();
        let chunk = vec![1; 256 * 1024];
        let mut left = TOTAL;
        while left > 0 {
            left -= write(&mut conn, &chunk[..left.min(chunk.len())])
                .await
                .expect("the client keeps reading");
        }
        assert_eq!(
            tokio::task::spawn_blocking(move || reader.join().unwrap())
                .await
                .unwrap(),
            TOTAL
        );
        // Far longer than the limit in all.
        assert!(
            started.elapsed() > Duration::from_millis(600),
            "{:?}",
            started.elapsed()
        );
    }

    /// A client so slow that the system does not call the socket writable
    /// within the limit, but which takes some bytes all the time.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_reader_too_slow_for_the_buffer_is_not_cut_off() {
        // Well above the pause of the reader and the step in which the
        // client's side confirms what it took, so that a runner that holds
        // the reader back for a while does not look like a client that stopped.
        let limit = Duration::from_millis(2000);
        let (mut conn, mut client) = pair(limit).await;
        // Large buffers, as the system gives a fast connection.
        let size: libc::c_int = 4 * 1024 * 1024;
        // SAFETY: the option takes one int.
        unsafe {
            libc::setsockopt(
                conn.io.inner().as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_SNDBUF,
                (&raw const size).cast(),
                std::mem::size_of::<libc::c_int>() as libc::socklen_t,
            );
        }
        // A small receive buffer of the client, whatever the host gives by
        // default: a write then waits for the reader through several of the
        // steps in which the client's side confirms what it took, and stays
        // blocked for longer than the limit.
        let size: libc::c_int = 8 * 1024;
        // SAFETY: the option takes one int.
        unsafe {
            libc::setsockopt(
                std::os::fd::AsRawFd::as_raw_fd(&client),
                libc::SOL_SOCKET,
                libc::SO_RCVBUF,
                (&raw const size).cast(),
                std::mem::size_of::<libc::c_int>() as libc::socklen_t,
            );
        }
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stopped = stop.clone();
        // Small reads with a pause well under the limit. A host that caps the
        // socket buffers then still leaves a write blocked for longer than the
        // limit, while the client keeps taking bytes and must not be cut off.
        let reader = std::thread::spawn(move || {
            let mut buf = vec![0; 16 * 1024];
            while !stopped.load(std::sync::atomic::Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(40));
                client.read_exact(&mut buf).unwrap();
            }
            client
        });
        let chunk = vec![1; 64 * 1024];
        let (started, mut longest) = (Instant::now(), Duration::ZERO);
        while started.elapsed() < Duration::from_secs(3) {
            let began = Instant::now();
            // Many times the limit passes; an error would be the cut-off.
            write(&mut conn, &chunk).await.expect("the client reads");
            longest = longest.max(began.elapsed());
        }
        assert!(longest > limit, "{longest:?}: proves nothing");
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let _client = tokio::task::spawn_blocking(move || reader.join().unwrap())
            .await
            .unwrap();
        // The same client stops: now the time runs out.
        let failed = loop {
            if let Err(e) = write(&mut conn, &chunk).await {
                break e;
            }
        };
        assert_eq!(failed.kind(), io::ErrorKind::TimedOut);
    }

    /// With nothing to write the time does not run: a connection that waits
    /// for an answer for a long while is written to afterwards as ever.
    #[tokio::test]
    async fn an_idle_connection_is_not_timed() {
        let (mut conn, mut client) = pair(Duration::from_millis(100)).await;
        assert_eq!(write(&mut conn, b"one").await.unwrap(), 3);
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(write(&mut conn, b"two").await.unwrap(), 3);
        let mut buf = [0; 6];
        client.read_exact(&mut buf).unwrap();
        assert_eq!(&buf, b"onetwo");
    }
}
