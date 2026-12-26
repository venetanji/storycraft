use super::*;
use std::{
    io,
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle},
    },
    ptr,
};
use windows_sys::Win32::{
    Foundation::{
        LocalFree, ERROR_NO_DATA, ERROR_PIPE_CONNECTED, ERROR_PIPE_LISTENING, INVALID_HANDLE_VALUE,
    },
    Security::{
        Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
        SECURITY_ATTRIBUTES,
    },
    Storage::FileSystem::{
        FILE_FLAG_DELETE_ON_CLOSE, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_SHARE_READ,
        PIPE_ACCESS_DUPLEX,
    },
    System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PeekNamedPipe, PIPE_NOWAIT,
        PIPE_REJECT_REMOTE_CLIENTS,
    },
};

pub struct Controller {
    pub(super) journal: Journal,
    stop: Arc<AtomicBool>,
    workers: Vec<thread::JoinHandle<()>>,
    _endpoint: File,
}

impl Controller {
    pub fn start(root: &Path, tx: ui_channel::Sender<Event>) -> Result<Self, String> {
        fs::create_dir_all(root).map_err(|e| e.to_string())?;
        let token = uuid::Uuid::new_v4().to_string();
        let name = format!(r"\\.\pipe\storycraft-{token}");
        // Reserve all instances before publishing the name in the private workspace.
        let pipes = (0..MAX_CLIENTS)
            .map(|i| Pipe::create(&name, i == 0))
            .collect::<io::Result<Vec<_>>>()
            .map_err(|e| e.to_string())?;
        // CREATE_NEW excludes a second editor. Windows deletes this file even on crash.
        let mut endpoint = OpenOptions::new()
            .create_new(true)
            .write(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
            .open(root.join("storycraft.sock"))
            .map_err(|e| format!("Cannot reserve control endpoint: {e}"))?;
        let journal = Journal::open(root)?;
        endpoint
            .write_all(token.as_bytes())
            .map_err(|e| e.to_string())?;
        let stop = Arc::new(AtomicBool::new(false));
        let workers = pipes
            .into_iter()
            .map(|mut pipe| {
                let stop = stop.clone();
                let tx = tx.clone();
                thread::spawn(move || {
                    let handle = pipe.file.as_raw_handle();
                    while !stop.load(Ordering::Acquire) {
                        // SAFETY: this worker owns the synchronous handle until it exits.
                        let connected = unsafe { ConnectNamedPipe(handle, ptr::null_mut()) };
                        if connected == 0 {
                            match io::Error::last_os_error().raw_os_error().map(|e| e as u32) {
                                Some(ERROR_PIPE_LISTENING) => {
                                    thread::sleep(Duration::from_millis(25));
                                    continue;
                                }
                                Some(ERROR_PIPE_CONNECTED) => {
                                    serve_client(&mut pipe, tx.clone(), &stop);
                                    let _ = pipe.flush();
                                }
                                Some(ERROR_NO_DATA) => (),
                                _ => break,
                            }
                            unsafe {
                                DisconnectNamedPipe(handle);
                            }
                        }
                    }
                })
            })
            .collect();
        Ok(Self {
            journal,
            stop,
            workers,
            _endpoint: endpoint,
        })
    }
}
impl Drop for Controller {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

pub(super) struct Pipe {
    file: File,
    deadline: Instant,
}
impl Pipe {
    fn create(name: &str, first: bool) -> io::Result<Self> {
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // Protected DACL with only OWNER RIGHTS. Never inherit a default Everyone ACE.
        let mut descriptor = ptr::null_mut();
        // SAFETY: both strings are NUL terminated. CreateNamedPipe copies the descriptor.
        unsafe {
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                windows_sys::core::w!("D:P(A;;GA;;;OW)"),
                SDDL_REVISION_1,
                &mut descriptor,
                ptr::null_mut(),
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let attributes = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: 0,
            };
            let flags = PIPE_ACCESS_DUPLEX
                | if first {
                    FILE_FLAG_FIRST_PIPE_INSTANCE
                } else {
                    0
                };
            let handle = CreateNamedPipeW(
                name.as_ptr(),
                flags,
                PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
                MAX_CLIENTS as u32,
                65536,
                65536,
                0,
                &attributes,
            );
            let error = io::Error::last_os_error();
            LocalFree(descriptor);
            if handle == INVALID_HANDLE_VALUE {
                return Err(error);
            }
            Ok(Self {
                file: File::from_raw_handle(handle),
                deadline: Instant::now(),
            })
        }
    }
    pub(super) fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        self.deadline = Instant::now() + timeout.unwrap_or(REQUEST_TIMEOUT);
        Ok(())
    }
    pub(super) fn set_write_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        self.set_read_timeout(timeout)
    }
    fn pause(&self) -> io::Result<()> {
        if Instant::now() >= self.deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        thread::sleep(Duration::from_millis(5));
        Ok(())
    }
}
impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        // A nonblocking File::read can report zero both before the first
        // byte arrives and after disconnect. Peek distinguishes these states.
        loop {
            let mut available = 0;
            // SAFETY: this worker owns the live handle and the output count.
            let ok = unsafe {
                PeekNamedPipe(
                    self.file.as_raw_handle(),
                    ptr::null_mut(),
                    0,
                    ptr::null_mut(),
                    &mut available,
                    ptr::null_mut(),
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            if available > 0 || buf.is_empty() {
                return self.file.read(buf);
            }
            self.pause()?;
        }
    }
}
impl Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        loop {
            // A nonblocking write larger than the pipe buffer can return
            // zero indefinitely. write_all advances through bounded chunks.
            match self.file.write(&buf[..buf.len().min(32768)]) {
                Ok(0) if !buf.is_empty() => self.pause()?,
                other => return other,
            }
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        // DisconnectNamedPipe discards unread bytes. Wait for the one-shot client
        // to close, bounded by the write deadline instead of FlushFileBuffers.
        let _ = self.read(&mut [0u8]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    #[test]
    fn private_bridge_round_trip_and_workspace_ownership() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = ui_channel::channel(&eframe::egui::Context::default());
        let bridge = Controller::start(dir.path(), tx.clone()).unwrap();
        let endpoint = dir.path().join("storycraft.sock");
        let token = fs::read_to_string(&endpoint).unwrap();
        assert!(Controller::start(dir.path(), tx.clone()).is_err());
        assert_eq!(fs::read_to_string(&endpoint).unwrap(), token);
        bridge.journal.persist().unwrap();
        bridge.journal.persist().unwrap();
        // A connected client can be descheduled before sending its first byte.
        let mut delayed = OpenOptions::new()
            .read(true)
            .write(true)
            .open(format!(r"\\.\pipe\storycraft-{token}"))
            .unwrap();
        thread::sleep(Duration::from_millis(100));
        delayed.write_all(b"invalid json\n").unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(delayed), &mut line).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&line).unwrap()["error"]["code"],
            -32600
        );
        let child = Command::new("node")
            .args([
                "--input-type=module",
                "--eval",
                r#"
                import {command} from './scripts/storycraft-mcp.mjs';
                for (let i=0;i<12;i++) {
                  const value=await command('projects.list',{index:i});
                  if (value.index!==i || value.notes.length!==150000) throw Error('bad response');
                }
            "#,
            ])
            .env("STORYCRAFT_DATA_DIR", dir.path())
            .env_remove("STORYCRAFT_SOCKET")
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        for index in 0..12 {
            let Ok(Event::Control(call)) = rx.recv_timeout(Duration::from_secs(15)) else {
                break;
            };
            assert_eq!(call.method, "projects.list");
            assert_eq!(call.params["index"], index);
            call.reply
                .send(json!({"id":call.id,"result":{"index":index,"notes":"x".repeat(150000)}}))
                .unwrap();
        }
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        drop(bridge);
        assert!(!endpoint.exists());
        let _next = Controller::start(dir.path(), tx).unwrap();
        assert_ne!(fs::read_to_string(&endpoint).unwrap(), token);
    }
}
