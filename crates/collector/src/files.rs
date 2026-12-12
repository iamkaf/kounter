use std::fs::File;
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::FileExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// A system file opened once and re-read from offset 0 each tick, into a buffer that is kept
/// between reads. Works for `/proc/stat`-style files and sysfs attributes, which regenerate
/// their contents on every read from the start.
#[derive(Debug)]
pub struct SysFile {
    file: File,
    /// Only grows; `read` returns the filled prefix.
    buf: Vec<u8>,
}

impl SysFile {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        Ok(Self {
            file: File::open(path)?,
            buf: Vec::new(),
        })
    }

    pub fn read(&mut self) -> io::Result<&[u8]> {
        let n = pread_all(&self.file, &mut self.buf)?;
        Ok(&self.buf[..n])
    }
}

/// Read all of `file` from offset 0 into `buf` and return the length read. `buf` only grows,
/// and its contents past the returned length are stale.
pub fn pread_all(file: &File, buf: &mut Vec<u8>) -> io::Result<usize> {
    pread(file, buf, false)
}

/// Only for /proc/PID/{stat,statm,io}. Linux emits each of these as a single
/// record, so a short read ending in a newline needs no second syscall for EOF.
/// Keep reading on a full buffer or a partial line, just as for larger files.
pub(crate) fn pread_pid(file: &File, buf: &mut Vec<u8>) -> io::Result<usize> {
    pread(file, buf, true)
}

fn pread(file: &File, buf: &mut Vec<u8>, single_record: bool) -> io::Result<usize> {
    if buf.len() < 4096 {
        buf.resize(4096, 0);
    }
    let mut len = 0;
    loop {
        if len == buf.len() {
            buf.resize(buf.len() * 2, 0);
        }
        match file.read_at(&mut buf[len..], len as u64) {
            Ok(0) => return Ok(len),
            Ok(n) => {
                len += n;
                if single_record && len < buf.len() && buf[len - 1] == b'\n' {
                    return Ok(len);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// `/proc` held open, listed with `getdents64` into a reused buffer. `std::fs::read_dir`
/// reopens the directory and allocates for every entry, which on a busy desktop (~1000
/// entries) cost more than reading the processes' stat files.
#[derive(Debug)]
pub struct ProcDir {
    dir: File,
    buf: Vec<u8>,
}

impl ProcDir {
    pub fn open() -> io::Result<Self> {
        let dir = File::options()
            .read(true)
            .custom_flags(libc::O_DIRECTORY)
            .open("/proc")?;
        Ok(Self {
            dir,
            buf: vec![0; 32 * 1024],
        })
    }

    /// Replace the contents of `pids` with every PID in `/proc`.
    pub fn pids(&mut self, pids: &mut Vec<u32>) -> io::Result<()> {
        pids.clear();
        let fd = self.dir.as_raw_fd();
        // SAFETY: `fd` is a directory this struct owns.
        if unsafe { libc::lseek(fd, 0, libc::SEEK_SET) } < 0 {
            return Err(io::Error::last_os_error());
        }
        loop {
            // SAFETY: the kernel writes at most `buf.len()` bytes into `buf`.
            let n = unsafe {
                libc::syscall(
                    libc::SYS_getdents64,
                    fd,
                    self.buf.as_mut_ptr(),
                    self.buf.len(),
                )
            };
            let n = match usize::try_from(n) {
                Ok(0) => return Ok(()),
                Ok(n) => n,
                Err(_) => return Err(io::Error::last_os_error()),
            };
            parse_dirents(&self.buf[..n], pids);
        }
    }
}

/// Records of `struct linux_dirent64`: d_ino (8 bytes), d_off (8), d_reclen (2), d_type (1),
/// then the NUL-terminated name.
fn parse_dirents(mut buf: &[u8], pids: &mut Vec<u32>) {
    const NAME: usize = 19;
    while buf.len() > NAME {
        let reclen = usize::from(u16::from_ne_bytes([buf[16], buf[17]]));
        if reclen <= NAME || reclen > buf.len() {
            return;
        }
        let name = &buf[NAME..reclen];
        let name = name.split(|&b| b == 0).next().unwrap_or(name);
        if let Some(pid) = crate::parse::parse_u64(name).and_then(|n| u32::try_from(n).ok()) {
            pids.push(pid);
        }
        buf = &buf[reclen..];
    }
}

/// Read a whole file into `buf`, reusing its allocation.
pub fn read_into(path: &str, buf: &mut Vec<u8>) -> io::Result<()> {
    buf.clear();
    File::open(path)?.read_to_end(buf)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    /// The sampler relies on an open `/proc` file regenerating its contents when read again
    /// from offset 0.
    #[test]
    fn open_proc_file_rereads_fresh() {
        let mut f = SysFile::open("/proc/self/stat").unwrap();
        let before = parse::pid_stat(f.read().unwrap()).unwrap().cpu_ticks;
        let start = std::time::Instant::now();
        let mut x = 0u64;
        while start.elapsed() < std::time::Duration::from_millis(100) {
            x = std::hint::black_box(x.wrapping_add(1));
        }
        let after = parse::pid_stat(f.read().unwrap()).unwrap().cpu_ticks;
        assert!(after > before, "{before} -> {after}");
    }

    #[test]
    fn pid_reads_replace_the_previous_record() {
        let mut buf = Vec::new();
        for name in ["pid_stat", "pid_io", "pid_statm", "pid_stat"] {
            let path = format!("tests/fixtures/{name}");
            let file = File::open(&path).unwrap();
            let n = pread_pid(&file, &mut buf).unwrap();
            assert_eq!(&buf[..n], std::fs::read(path).unwrap());
        }
    }

    #[test]
    fn lists_the_same_pids_as_read_dir() {
        let mut dir = ProcDir::open().unwrap();
        let mut pids = Vec::new();
        dir.pids(&mut pids).unwrap();
        // Listing twice exercises the rewind.
        dir.pids(&mut pids).unwrap();
        assert!(pids.contains(&std::process::id()));
        assert!(pids.contains(&1));
        let std_count = std::fs::read_dir("/proc")
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_str()
                    .is_some_and(|n| n.parse::<u32>().is_ok())
            })
            .count();
        // Processes come and go between the two listings.
        assert!(
            pids.len().abs_diff(std_count) < 20,
            "{} vs {std_count}",
            pids.len()
        );
    }

    #[test]
    fn grows_for_big_files() {
        let path = std::env::temp_dir().join(format!("kounter-test-{}", std::process::id()));
        let data: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&path, &data).unwrap();
        let mut f = SysFile::open(&path).unwrap();
        let read = f.read().unwrap().to_vec();
        let mut buf = Vec::new();
        let n = pread_pid(&f.file, &mut buf).unwrap();
        assert_eq!(&buf[..n], data);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(read, data);
    }
}
