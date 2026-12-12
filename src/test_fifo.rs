use std::ffi::CString;
use std::fs::{self, File};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

/// A private rendezvous for shell fixtures. The test owns the path, including on panic.
pub(crate) struct Fifo(PathBuf);

impl Fifo {
    pub(crate) fn new() -> Self {
        let path = std::env::temp_dir().join(format!("terma-{}.fifo", uuid::Uuid::new_v4()));
        let name = CString::new(path.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        Self(path)
    }

    pub(crate) fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }

    pub(crate) fn reader(&self) -> File {
        File::options()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&self.0)
            .unwrap()
    }
}

impl Drop for Fifo {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn wait_for_pipe(reader: &File) -> libc::c_short {
    let mut descriptor = libc::pollfd {
        fd: reader.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    assert_eq!(
        unsafe { libc::poll(&mut descriptor, 1, 3000) },
        1,
        "FIFO did not signal within 3 seconds"
    );
    descriptor.revents
}

pub(crate) fn assert_writers_closed(reader: &File) {
    // EOF does not depend on when the system reaps a dead descendant.
    assert_ne!(
        wait_for_pipe(reader) & libc::POLLHUP,
        0,
        "descendant still holds the inherited FIFO"
    );
}

pub(crate) fn assert_readable(reader: &File) {
    assert_ne!(
        wait_for_pipe(reader) & libc::POLLIN,
        0,
        "writer closed without signaling completion"
    );
}
