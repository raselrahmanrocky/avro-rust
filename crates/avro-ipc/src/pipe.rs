//! Named Pipe transport for the UI <-> TSF state sync.
//!
//! The UI runs one [`PipeServer`] and broadcasts to every connected document
//! process. Each TSF instance runs one [`PipeClient`]. Frames are the
//! length-prefixed JSON messages from [`crate::protocol`].

/// Default pipe name shared by the UI and the text service.
pub const PIPE_NAME: &str = r"\\.\pipe\avro_rust_ipc";

#[cfg(windows)]
pub use windows_impl::{PipeClient, PipeReader, PipeServer, PipeWriter};

#[cfg(not(windows))]
pub use stub_impl::{PipeClient, PipeReader, PipeServer, PipeWriter};

#[cfg(windows)]
mod windows_impl {
    use std::io::{self, Read, Write};
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex, mpsc};
    use std::thread;

    use windows::Win32::Foundation::{
        ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE, HANDLE,
        INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT, WIN32_ERROR,
    };
    use windows::Win32::Security::SECURITY_ATTRIBUTES;
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
    };
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_READMODE_BYTE,
        PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
    use windows::core::PCWSTR;

    use super::PIPE_NAME;
    use crate::protocol::{IpcMessage, read_message, write_message};

    const WAIT_SLICE_MS: u32 = 50;
    const WRITE_TIMEOUT_MS: u32 = 2_000;

    fn wide(name: &str) -> Vec<u16> {
        name.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn pipe_mode() -> windows::Win32::System::Pipes::NAMED_PIPE_MODE {
        PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS
    }

    fn overlapped_event() -> io::Result<OwnedHandle> {
        // SAFETY: the call creates an unnamed manual-reset event on success.
        let event =
            unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.map_err(io::Error::other)?;
        // SAFETY: ownership of the fresh event handle moves into OwnedHandle.
        Ok(unsafe { OwnedHandle::from_raw_handle(event.0 as RawHandle) })
    }

    fn cancel_pending(handle: HANDLE, overlapped: &OVERLAPPED) {
        // SAFETY: `overlapped` belongs to the pending operation on `handle`.
        let _ = unsafe { CancelIoEx(handle, Some(overlapped)) };
        let mut transferred = 0_u32;
        // SAFETY: waiting for the cancelled operation keeps its buffers alive.
        let _ = unsafe { GetOverlappedResult(handle, overlapped, &raw mut transferred, true) };
    }

    fn finish_overlapped(handle: HANDLE, overlapped: &OVERLAPPED) -> io::Result<usize> {
        let mut transferred = 0_u32;
        // SAFETY: the operation completed; reading its result does not block.
        unsafe { GetOverlappedResult(handle, overlapped, &raw mut transferred, false) }
            .map_err(io::Error::other)?;
        Ok(transferred as usize)
    }

    fn wait_for_overlapped(
        handle: HANDLE,
        event: &OwnedHandle,
        overlapped: &OVERLAPPED,
        stop: Option<&AtomicBool>,
        timeout_ms: Option<u32>,
    ) -> io::Result<usize> {
        let event_handle = HANDLE(event.as_raw_handle());
        let mut waited = 0_u32;
        loop {
            // SAFETY: `event_handle` is a live event owned by the caller.
            let wait = unsafe { WaitForSingleObject(event_handle, WAIT_SLICE_MS) };
            if wait == WAIT_OBJECT_0 {
                return finish_overlapped(handle, overlapped);
            }
            if wait != WAIT_TIMEOUT {
                cancel_pending(handle, overlapped);
                return Err(io::Error::other("pipe operation wait failed"));
            }
            waited = waited.saturating_add(WAIT_SLICE_MS);
            if stop.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
                cancel_pending(handle, overlapped);
                return Err(io::Error::other("stopped"));
            }
            if timeout_ms.is_some_and(|limit| waited >= limit) {
                cancel_pending(handle, overlapped);
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "pipe operation timed out",
                ));
            }
        }
    }

    fn is_pending(error: &windows::core::Error) -> bool {
        WIN32_ERROR::from_error(error) == Some(ERROR_IO_PENDING)
    }

    fn read_chunk(
        pipe: &OwnedHandle,
        buf: &mut [u8],
        stop: Option<&AtomicBool>,
    ) -> io::Result<usize> {
        if stop.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
            return Err(io::Error::other("stopped"));
        }
        let event = overlapped_event()?;
        let mut overlapped = OVERLAPPED {
            hEvent: HANDLE(event.as_raw_handle()),
            ..OVERLAPPED::default()
        };
        let handle = HANDLE(pipe.as_raw_handle());
        // SAFETY: `buf` and `overlapped` stay alive until the operation finishes.
        let pending = match unsafe { ReadFile(handle, Some(buf), None, Some(&raw mut overlapped)) }
        {
            Ok(()) => false,
            Err(error) if is_pending(&error) => true,
            Err(error) => return Err(io::Error::other(error)),
        };
        if pending {
            wait_for_overlapped(handle, &event, &overlapped, stop, None)
        } else {
            finish_overlapped(handle, &overlapped)
        }
    }

    fn write_chunk(pipe: &OwnedHandle, bytes: &[u8]) -> io::Result<usize> {
        let event = overlapped_event()?;
        let mut overlapped = OVERLAPPED {
            hEvent: HANDLE(event.as_raw_handle()),
            ..OVERLAPPED::default()
        };
        let handle = HANDLE(pipe.as_raw_handle());
        // SAFETY: `bytes` and `overlapped` stay alive until the operation finishes.
        let pending =
            match unsafe { WriteFile(handle, Some(bytes), None, Some(&raw mut overlapped)) } {
                Ok(()) => false,
                Err(error) if is_pending(&error) => true,
                Err(error) => return Err(io::Error::other(error)),
            };
        if pending {
            wait_for_overlapped(handle, &event, &overlapped, None, Some(WRITE_TIMEOUT_MS))
        } else {
            finish_overlapped(handle, &overlapped)
        }
    }

    struct PipeReaderAdapter<'a> {
        handle: &'a OwnedHandle,
        stop: Option<&'a AtomicBool>,
    }

    impl Read for PipeReaderAdapter<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            read_chunk(self.handle, buf, self.stop)
        }
    }

    struct PipeWriterAdapter<'a> {
        handle: &'a OwnedHandle,
    }

    impl Write for PipeWriterAdapter<'_> {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            write_chunk(self.handle, buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn connect_instance(handle: HANDLE, shutdown: &AtomicBool) -> bool {
        let Ok(event) = overlapped_event() else {
            return false;
        };
        let mut overlapped = OVERLAPPED {
            hEvent: HANDLE(event.as_raw_handle()),
            ..OVERLAPPED::default()
        };
        // SAFETY: the instance is fresh and `overlapped` lives until completion.
        let pending = match unsafe { ConnectNamedPipe(handle, Some(&raw mut overlapped)) } {
            Ok(()) => false,
            Err(error) => match WIN32_ERROR::from_error(&error) {
                Some(ERROR_PIPE_CONNECTED) => return true,
                Some(ERROR_IO_PENDING) => true,
                _ => return false,
            },
        };
        if !pending {
            return finish_overlapped(handle, &overlapped).is_ok();
        }
        loop {
            // SAFETY: the event belongs to the pending connect operation.
            let wait = unsafe { WaitForSingleObject(overlapped.hEvent, WAIT_SLICE_MS) };
            if wait == WAIT_OBJECT_0 {
                return finish_overlapped(handle, &overlapped).is_ok();
            }
            if wait != WAIT_TIMEOUT {
                cancel_pending(handle, &overlapped);
                return false;
            }
            if shutdown.load(Ordering::SeqCst) {
                cancel_pending(handle, &overlapped);
                return false;
            }
        }
    }

    struct Client {
        id: u64,
        pid: u32,
        handle: Arc<OwnedHandle>,
    }

    struct ServerShared {
        clients: Mutex<Vec<Client>>,
        shutdown: AtomicBool,
        next_id: AtomicU64,
    }

    /// Accepts document-process connections and exchanges messages with them.
    pub struct PipeServer {
        incoming: mpsc::Receiver<IpcMessage>,
        shared: Arc<ServerShared>,
    }

    impl PipeServer {
        /// Starts a server on the default pipe name.
        ///
        /// # Errors
        ///
        /// When the accept thread cannot be started.
        pub fn start() -> io::Result<Self> {
            Self::start_named(PIPE_NAME)
        }

        /// Starts a server on a caller-chosen pipe name.
        ///
        /// # Errors
        ///
        /// When the accept thread cannot be started.
        pub fn start_named(name: &str) -> io::Result<Self> {
            let (sender, incoming) = mpsc::channel();
            let shared = Arc::new(ServerShared {
                clients: Mutex::new(Vec::new()),
                shutdown: AtomicBool::new(false),
                next_id: AtomicU64::new(1),
            });
            let thread_shared = Arc::clone(&shared);
            let thread_name = name.to_owned();
            thread::Builder::new()
                .name(String::from("avro-ipc-server"))
                .spawn(move || accept_loop(&thread_name, thread_shared, sender))?;
            Ok(Self { incoming, shared })
        }

        /// Returns one queued message without blocking.
        #[must_use]
        pub fn try_recv(&self) -> Option<IpcMessage> {
            self.incoming.try_recv().ok()
        }

        /// Broadcasts `message` to every connected client and answers how many
        /// writes succeeded.
        pub fn broadcast(&self, message: &IpcMessage) -> usize {
            let mut clients = self
                .shared
                .clients
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            let mut delivered = 0;
            clients.retain(|client| {
                let mut writer = PipeWriterAdapter {
                    handle: &client.handle,
                };
                match write_message(&mut writer, message) {
                    Ok(()) => {
                        delivered += 1;
                        true
                    }
                    Err(_) => false,
                }
            });
            delivered
        }

        /// Answers how many document processes are currently connected.
        #[must_use]
        pub fn client_count(&self) -> usize {
            self.shared
                .clients
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .len()
        }

        /// The process ids of the document processes currently connected.
        #[must_use]
        pub fn client_pids(&self) -> Vec<u32> {
            self.shared
                .clients
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .iter()
                .map(|client| client.pid)
                .collect()
        }
    }

    impl Drop for PipeServer {
        fn drop(&mut self) {
            self.shared.shutdown.store(true, Ordering::SeqCst);
        }
    }

    fn accept_loop(name: &str, shared: Arc<ServerShared>, sender: mpsc::Sender<IpcMessage>) {
        let name = wide(name);
        while !shared.shutdown.load(Ordering::SeqCst) {
            // SAFETY: the name is NUL-terminated and no security attributes are
            // requested, so the pipe uses the default descriptor.
            let handle = unsafe {
                CreateNamedPipeW(
                    PCWSTR(name.as_ptr()),
                    PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
                    pipe_mode(),
                    PIPE_UNLIMITED_INSTANCES,
                    4096,
                    4096,
                    0,
                    None::<*const SECURITY_ATTRIBUTES>,
                )
            };
            if handle.is_invalid() || handle == INVALID_HANDLE_VALUE {
                break;
            }
            if !connect_instance(handle, &shared.shutdown) {
                // SAFETY: the instance was never handed out; closing releases it.
                let _ = unsafe { windows::Win32::Foundation::CloseHandle(handle) };
                continue;
            }
            if shared.shutdown.load(Ordering::SeqCst) {
                // SAFETY: the instance is no longer needed after shutdown.
                let _ = unsafe { windows::Win32::Foundation::CloseHandle(handle) };
                break;
            }
            let mut pid = 0_u32;
            // SAFETY: the pipe is connected and `pid` is a live out-pointer.
            let _ = unsafe { GetNamedPipeClientProcessId(handle, &raw mut pid) };
            // SAFETY: ownership of the connected handle moves into OwnedHandle.
            let owned = unsafe { OwnedHandle::from_raw_handle(handle.0 as RawHandle) };
            let connection = Arc::new(owned);
            let id = shared.next_id.fetch_add(1, Ordering::Relaxed);
            shared
                .clients
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .push(Client {
                    id,
                    pid,
                    handle: Arc::clone(&connection),
                });
            let reader_shared = Arc::clone(&shared);
            let reader_sender = sender.clone();
            let _ = thread::Builder::new()
                .name(String::from("avro-ipc-client-reader"))
                .spawn(move || {
                    let mut reader = PipeReaderAdapter {
                        handle: &connection,
                        stop: Some(&reader_shared.shutdown),
                    };
                    while let Ok(message) = read_message(&mut reader) {
                        if reader_sender.send(message).is_err() {
                            break;
                        }
                    }
                    reader_shared
                        .clients
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner())
                        .retain(|client| client.id != id);
                });
        }
    }

    /// The TSF side of one Named Pipe connection.
    pub struct PipeClient {
        handle: Arc<OwnedHandle>,
    }

    impl PipeClient {
        /// Connects to the default pipe name.
        ///
        /// # Errors
        ///
        /// When the UI server is not running or refuses the connection.
        pub fn connect() -> io::Result<Self> {
            Self::connect_to(PIPE_NAME)
        }

        /// Connects to a caller-chosen pipe name.
        ///
        /// # Errors
        ///
        /// When the server is unavailable or the pipe cannot be opened.
        pub fn connect_to(name: &str) -> io::Result<Self> {
            let name = wide(name);
            // SAFETY: the name is NUL-terminated and the remaining arguments
            // are the documented values for an overlapped read/write client.
            let handle = unsafe {
                CreateFileW(
                    PCWSTR(name.as_ptr()),
                    GENERIC_READ.0 | GENERIC_WRITE.0,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    None::<*const SECURITY_ATTRIBUTES>,
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    None,
                )
            }
            .map_err(io::Error::other)?;
            // SAFETY: the handle is freshly opened and owned by this value.
            let handle = unsafe { OwnedHandle::from_raw_handle(handle.0 as RawHandle) };
            Ok(Self {
                handle: Arc::new(handle),
            })
        }

        /// Sends one message to the UI.
        ///
        /// # Errors
        ///
        /// When the pipe is disconnected or the message cannot be encoded.
        pub fn send(&mut self, message: &IpcMessage) -> io::Result<()> {
            let mut writer = PipeWriterAdapter {
                handle: &self.handle,
            };
            write_message(&mut writer, message)
        }

        /// Blocks for the next message from the UI.
        ///
        /// # Errors
        ///
        /// When the UI closes the pipe or sends an invalid frame.
        pub fn recv(&mut self) -> io::Result<IpcMessage> {
            let mut reader = PipeReaderAdapter {
                handle: &self.handle,
                stop: None,
            };
            read_message(&mut reader)
        }

        /// Splits the connection into a blocking reader and a writer.
        #[must_use]
        pub fn split(self) -> (PipeReader, PipeWriter) {
            (
                PipeReader {
                    handle: Arc::clone(&self.handle),
                },
                PipeWriter {
                    handle: self.handle,
                },
            )
        }

        /// The raw pipe handle, for callers that need to wait on it.
        #[must_use]
        pub fn raw_handle(&self) -> RawHandle {
            self.handle.as_raw_handle()
        }
    }

    /// The receiving half of a TSF pipe connection.
    pub struct PipeReader {
        handle: Arc<OwnedHandle>,
    }

    impl PipeReader {
        /// Blocks for the next message from the UI.
        ///
        /// # Errors
        ///
        /// When the UI closes the pipe or sends an invalid frame.
        pub fn recv(&mut self) -> io::Result<IpcMessage> {
            let mut reader = PipeReaderAdapter {
                handle: &self.handle,
                stop: None,
            };
            read_message(&mut reader)
        }

        /// Waits for the next message while checking `stop` between polls.
        ///
        /// # Errors
        ///
        /// Returns [`io::ErrorKind::Interrupted`] once `stop` is set, or the
        /// regular pipe errors.
        pub fn recv_stoppable(
            &mut self,
            stop: &std::sync::atomic::AtomicBool,
        ) -> io::Result<IpcMessage> {
            let mut reader = PipeReaderAdapter {
                handle: &self.handle,
                stop: Some(stop),
            };
            match read_message(&mut reader) {
                Err(_) if stop.load(Ordering::SeqCst) => {
                    Err(io::Error::new(io::ErrorKind::Interrupted, "stopped"))
                }
                result => result,
            }
        }
    }

    /// The sending half of a TSF pipe connection.
    pub struct PipeWriter {
        handle: Arc<OwnedHandle>,
    }

    impl PipeWriter {
        /// Sends one message to the UI.
        ///
        /// # Errors
        ///
        /// When the pipe is disconnected or the message cannot be encoded.
        pub fn send(&mut self, message: &IpcMessage) -> io::Result<()> {
            let mut writer = PipeWriterAdapter {
                handle: &self.handle,
            };
            write_message(&mut writer, message)
        }
    }
}

#[cfg(not(windows))]
mod stub_impl {
    use std::io;

    use super::PIPE_NAME;
    use crate::protocol::IpcMessage;

    /// Non-Windows placeholder matching the Windows server surface.
    pub struct PipeServer {
        name: String,
    }

    impl PipeServer {
        /// Returns an unsupported-platform error.
        ///
        /// # Errors
        ///
        /// Always on non-Windows targets.
        pub fn start() -> io::Result<Self> {
            Self::start_named(PIPE_NAME)
        }

        /// Returns an unsupported-platform error.
        ///
        /// # Errors
        ///
        /// Always on non-Windows targets.
        pub fn start_named(name: &str) -> io::Result<Self> {
            Ok(Self {
                name: name.to_owned(),
            })
        }

        /// Returns no queued messages.
        #[must_use]
        pub fn try_recv(&self) -> Option<IpcMessage> {
            None
        }

        /// Answers zero delivered clients.
        pub fn broadcast(&self, _message: &IpcMessage) -> usize {
            0
        }

        /// Answers zero connected clients.
        #[must_use]
        pub fn client_count(&self) -> usize {
            0
        }

        /// Answers no connected client process ids.
        #[must_use]
        pub fn client_pids(&self) -> Vec<u32> {
            Vec::new()
        }
    }

    /// Non-Windows placeholder matching the Windows client surface.
    pub struct PipeClient {
        _name: String,
    }

    impl PipeClient {
        /// Returns an unsupported-platform error.
        ///
        /// # Errors
        ///
        /// Always on non-Windows targets.
        pub fn connect() -> io::Result<Self> {
            Self::connect_to(PIPE_NAME)
        }

        /// Returns an unsupported-platform error.
        ///
        /// # Errors
        ///
        /// Always on non-Windows targets.
        pub fn connect_to(name: &str) -> io::Result<Self> {
            let _ = name;
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Named Pipe IPC is only available on Windows",
            ))
        }

        /// Returns an unsupported-platform error.
        ///
        /// # Errors
        ///
        /// Always on non-Windows targets.
        pub fn send(&mut self, _message: &IpcMessage) -> io::Result<()> {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Named Pipe IPC is only available on Windows",
            ))
        }

        /// Returns an unsupported-platform error.
        ///
        /// # Errors
        ///
        /// Always on non-Windows targets.
        pub fn recv(&mut self) -> io::Result<IpcMessage> {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Named Pipe IPC is only available on Windows",
            ))
        }

        /// Splits into inert reader and writer halves.
        #[must_use]
        pub fn split(self) -> (PipeReader, PipeWriter) {
            (PipeReader, PipeWriter)
        }
    }

    /// Non-Windows placeholder reader.
    pub struct PipeReader;

    impl PipeReader {
        /// Returns an unsupported-platform error.
        ///
        /// # Errors
        ///
        /// Always on non-Windows targets.
        pub fn recv(&mut self) -> io::Result<IpcMessage> {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Named Pipe IPC is only available on Windows",
            ))
        }

        /// Returns an unsupported-platform error.
        ///
        /// # Errors
        ///
        /// Always on non-Windows targets.
        pub fn recv_stoppable(
            &mut self,
            _stop: &std::sync::atomic::AtomicBool,
        ) -> io::Result<IpcMessage> {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Named Pipe IPC is only available on Windows",
            ))
        }
    }

    /// Non-Windows placeholder writer.
    pub struct PipeWriter;

    impl PipeWriter {
        /// Returns an unsupported-platform error.
        ///
        /// # Errors
        ///
        /// Always on non-Windows targets.
        pub fn send(&mut self, _message: &IpcMessage) -> io::Result<()> {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Named Pipe IPC is only available on Windows",
            ))
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use super::{PipeClient, PipeServer};
    use crate::protocol::{IpcMessage, KeyboardLayout, OutputMode, WindowsProfileKind};

    fn unique_pipe() -> String {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        format!(
            r"\\.\pipe\avro_rust_ipc_test_{}_{}",
            std::process::id(),
            nanos
        )
    }

    fn wait_until(mut check: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if check() {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        check()
    }

    fn connect_with_retry(name: &str) -> PipeClient {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match PipeClient::connect_to(name) {
                Ok(client) => return client,
                Err(_) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
                Err(error) => panic!("client connects: {error}"),
            }
        }
    }

    #[test]
    fn a_client_round_trips_messages_and_reports_its_pid() {
        let name = unique_pipe();
        let server = PipeServer::start_named(&name).expect("server starts");
        let mut client = connect_with_retry(&name);
        let pid = std::process::id();
        assert!(wait_until(|| server.client_pids().contains(&pid)));

        let sent = IpcMessage::SetEngineStateFromUi {
            seq_id: 3,
            output_mode: OutputMode::Unicode,
            keyboard_layout: KeyboardLayout::Fixed,
            target_profile: WindowsProfileKind::AvroBangla,
        };
        client.send(&sent).expect("client sends");
        let mut received = None;
        assert!(wait_until(|| {
            received = server.try_recv();
            received.is_some()
        }));
        assert_eq!(received, Some(sent));

        let reply = IpcMessage::SyncStateResponse {
            seq_id: 4,
            output_mode: OutputMode::Unicode,
            keyboard_layout: KeyboardLayout::Fixed,
        };
        assert_eq!(server.broadcast(&reply), 1);
        assert_eq!(client.recv().expect("client receives"), reply);
    }

    #[test]
    fn a_split_reader_receives_until_the_stop_flag() {
        let name = unique_pipe();
        let server = PipeServer::start_named(&name).expect("server starts");
        let client = connect_with_retry(&name);
        let pid = std::process::id();
        assert!(wait_until(|| server.client_pids().contains(&pid)));

        let (mut reader, _writer) = client.split();
        let stop = AtomicBool::new(false);
        let message = IpcMessage::WindowsProfileActivated {
            seq_id: 4,
            activated_profile: WindowsProfileKind::SystemEnglish,
        };
        assert_eq!(server.broadcast(&message), 1);
        assert_eq!(
            reader.recv_stoppable(&stop).expect("reader receives"),
            message
        );
        stop.store(true, Ordering::SeqCst);
        let error = reader
            .recv_stoppable(&stop)
            .expect_err("stop interrupts the wait");
        assert_eq!(error.kind(), std::io::ErrorKind::Interrupted);
    }
}
