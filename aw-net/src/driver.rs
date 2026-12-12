use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::os::unix::io::AsRawFd;

pub struct LowLatencySocketConfig {
    pub busy_poll_us: u32,
    pub recv_buffer_bytes: i32,
    pub send_buffer_bytes: i32,
    pub non_blocking: bool,
}

impl Default for LowLatencySocketConfig {
    fn default() -> Self {
        Self {
            busy_poll_us: 50,
            recv_buffer_bytes: 16 * 1024 * 1024,
            send_buffer_bytes: 16 * 1024 * 1024,
            non_blocking: true,
        }
    }
}

pub struct LiveNetworkEndpoint {
    stream: TcpStream,
}

impl LiveNetworkEndpoint {
    pub fn connect(addr: &str, config: &LowLatencySocketConfig) -> io::Result<Self> {
        let stream = TcpStream::connect(addr)?;
        stream.set_nodelay(true)?;
        stream.set_nonblocking(config.non_blocking)?;

        let fd = stream.as_raw_fd();

        // SAFETY: configuring low-level socket options on valid file descriptor
        unsafe {
            let busy_poll = config.busy_poll_us as libc::c_int;
            libc::setsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_BUSY_POLL,
                &busy_poll as *const _ as *const libc::c_void,
                core::mem::size_of::<libc::c_int>() as libc::socklen_t,
            );

            let quickack: libc::c_int = 1;
            libc::setsockopt(
                fd,
                libc::IPPROTO_TCP,
                libc::TCP_QUICKACK,
                &quickack as *const _ as *const libc::c_void,
                core::mem::size_of::<libc::c_int>() as libc::socklen_t,
            );

            let rcvbuf = config.recv_buffer_bytes as libc::c_int;
            libc::setsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_RCVBUFFORCE,
                &rcvbuf as *const _ as *const libc::c_void,
                core::mem::size_of::<libc::c_int>() as libc::socklen_t,
            );

            let sndbuf = config.send_buffer_bytes as libc::c_int;
            libc::setsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_SNDBUFFORCE,
                &sndbuf as *const _ as *const libc::c_void,
                core::mem::size_of::<libc::c_int>() as libc::socklen_t,
            );
        }

        Ok(Self { stream })
    }

    #[inline(always)]
    pub fn read_direct(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.stream.read(buf) {
            Ok(n) => Ok(n),
            Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => Ok(0),
            Err(e) => Err(e),
        }
    }

    #[inline(always)]
    pub fn write_direct(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stream.write(buf)
    }

    #[inline(always)]
    pub fn flush_direct(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}
