use std::{
    io::{self, ErrorKind, Read, Write},
    net::{Ipv4Addr, TcpStream, UdpSocket},
    sync::Arc,
    task::Wake,
    time::Instant,
};

pub(super) struct Socket {
    pub tcp: TcpStream,
    pub read_until: Option<Instant>,
    pub read_once: bool,
    pub pong_due: Option<Instant>,
}

impl Read for Socket {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let Some(deadline) = self.read_until {
            // Yield between TCP reads even when tungstenite is assembling a frame.
            if self.read_once || Instant::now() >= deadline {
                return Err(ErrorKind::WouldBlock.into());
            }
            let size = self.tcp.read(buf)?;
            self.read_once = size != 0;
            return Ok(size);
        }
        self.tcp.read(buf)
    }
}

impl Write for Socket {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.read_until.is_none() {
            return self.tcp.write(buf);
        }
        let deadline = Instant::now() + super::CONNECT_TIMEOUT;
        let deadline = self.pong_due.map_or(deadline, |due| due.min(deadline));
        loop {
            if Instant::now() >= deadline {
                return Err(ErrorKind::TimedOut.into());
            }
            match self.tcp.write(buf) {
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    wait(&self.tcp, None, true, deadline)?;
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                result => return result,
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.tcp.flush()
    }
}

pub(super) struct QueueWake(pub UdpSocket);

impl QueueWake {
    pub fn new() -> io::Result<Arc<Self>> {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
        socket.connect(socket.local_addr()?)?;
        socket.set_nonblocking(true)?;
        Ok(Arc::new(Self(socket)))
    }
}

impl Wake for QueueWake {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        while let Err(error) = self.0.send(&[0]) {
            if error.kind() != ErrorKind::Interrupted {
                break;
            }
        }
    }
}

pub(super) fn wait(
    tcp: &TcpStream,
    wake: Option<&UdpSocket>,
    writing: bool,
    deadline: Instant,
) -> io::Result<()> {
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(());
        }
        let timeout = remaining.as_millis().max(1).min(i32::MAX as u128) as i32;
        match poll(tcp, wake, writing, timeout) {
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            result => return result,
        }
    }
}

#[cfg(unix)]
fn poll(tcp: &TcpStream, wake: Option<&UdpSocket>, writing: bool, timeout: i32) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    let mut fds = [
        libc::pollfd {
            fd: tcp.as_raw_fd(),
            events: if writing { libc::POLLOUT } else { libc::POLLIN },
            revents: 0,
        },
        libc::pollfd {
            fd: wake.map_or(-1, AsRawFd::as_raw_fd),
            events: libc::POLLIN,
            revents: 0,
        },
    ];
    // SAFETY: Both entries are initialized, and the borrowed sockets outlive the call.
    if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(windows)]
fn poll(tcp: &TcpStream, wake: Option<&UdpSocket>, writing: bool, timeout: i32) -> io::Result<()> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{
        POLLRDNORM, POLLWRNORM, WSAGetLastError, WSAPOLLFD, WSAPoll,
    };
    let mut fds = [
        WSAPOLLFD {
            fd: tcp.as_raw_socket() as usize,
            events: if writing { POLLWRNORM } else { POLLRDNORM },
            revents: 0,
        },
        WSAPOLLFD {
            fd: wake.map_or(0, |socket| socket.as_raw_socket() as usize),
            events: POLLRDNORM,
            revents: 0,
        },
    ];
    let count = if wake.is_some() { 2 } else { 1 };
    // SAFETY: Both entries are initialized, and the borrowed sockets outlive the call.
    if unsafe { WSAPoll(fds.as_mut_ptr(), count, timeout) } < 0 {
        // SAFETY: Read the error from the failed Winsock call on this thread.
        return Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() }));
    }
    Ok(())
}
