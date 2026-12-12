use std::io::{self, BufRead, BufReader, Read};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
use std::os::unix::net::UnixStream;

/// A buffered request source that can identify the descriptor needed for its next refill.
pub trait DriverInput: BufRead {
    /// Return `None` if `fill_buf` can return immediately, including at EOF.
    fn blocking_fd(&self) -> Option<BorrowedFd<'_>>;
}

impl<R: Read + AsFd> DriverInput for BufReader<R> {
    fn blocking_fd(&self) -> Option<BorrowedFd<'_>> {
        self.buffer().is_empty().then(|| self.get_ref().as_fd())
    }
}

impl DriverInput for &[u8] {
    fn blocking_fd(&self) -> Option<BorrowedFd<'_>> {
        None
    }
}

impl<T: AsRef<[u8]>> DriverInput for io::Cursor<T> {
    fn blocking_fd(&self) -> Option<BorrowedFd<'_>> {
        None
    }
}

pub(super) struct Interruptible<R> {
    pub reader: R,
    pub output_closed: UnixStream,
}

impl<R: DriverInput> BufRead for Interruptible<R> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        // Check every refill, not just the start of a line: a client may stop mid-request.
        if let Some(input) = self.reader.blocking_fd() {
            let mut fds = [input, self.output_closed.as_fd()].map(|fd| libc::pollfd {
                fd: fd.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            });
            // Both descriptors stay borrowed through poll. BufRead::lines retries EINTR.
            if unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) } < 0 {
                return Err(io::Error::last_os_error());
            }
            if fds[1].revents != 0 {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
        }
        self.reader.fill_buf()
    }

    fn consume(&mut self, count: usize) {
        self.reader.consume(count);
    }
}

impl<R: DriverInput> Read for Interruptible<R> {
    fn read(&mut self, dest: &mut [u8]) -> io::Result<usize> {
        let count = self.fill_buf()?.read(dest)?;
        self.consume(count);
        Ok(count)
    }
}
