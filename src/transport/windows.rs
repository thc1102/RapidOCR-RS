use std::{
    cell::Cell,
    ffi::c_void,
    io::{self, Read, Write},
    mem, ptr,
    time::{Duration, Instant},
};

use windows_sys::Win32::{
    Foundation::{
        CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_BROKEN_PIPE,
        ERROR_INSUFFICIENT_BUFFER, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_PIPE_BUSY,
        ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED, ERROR_SEM_TIMEOUT, GENERIC_READ,
        GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0, WAIT_TIMEOUT,
    },
    Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        SDDL_REVISION_1,
    },
    Security::{
        GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
        TokenUser,
    },
    Storage::FileSystem::{
        CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, OPEN_EXISTING,
        PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
    },
    System::{
        IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
        Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, WaitNamedPipeW,
        },
        Threading::{
            CreateEventW, GetCurrentProcess, INFINITE, OpenProcessToken, ResetEvent,
            WaitForSingleObject,
        },
    },
};

const PIPE_PREFIX: &str = r"\\.\pipe\";
const PIPE_BUFFER_BYTES: u32 = 64 * 1024;
const MAX_PIPE_PATH_UTF16: usize = 256;
const CONNECT_RETRY_WINDOW: Duration = Duration::from_secs(5);

/// Owner of a Win32 handle; closing an invalid or null handle is skipped.
struct OwnedHandle(HANDLE);

impl OwnedHandle {
    fn new(handle: HANDLE) -> io::Result<Self> {
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(handle))
    }

    fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

/// Owned wide string returned by an API that documents `LocalFree`.
struct LocalWide(*mut u16);

impl Drop for LocalWide {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                LocalFree(self.0.cast::<c_void>());
            }
        }
    }
}

/// Owned security descriptor returned by the Win32 security APIs.
struct SecurityDescriptor(PSECURITY_DESCRIPTOR);

impl SecurityDescriptor {
    fn owner_only() -> io::Result<Self> {
        let sid = current_user_sid_string()?;
        let sddl = format!("O:{sid}D:P(A;;GA;;;{sid})");
        let wide = to_wide(&sddl);
        let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(descriptor))
    }
}

impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                LocalFree(self.0.cast::<c_void>());
            }
        }
    }
}

fn to_wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wide_to_string(value: *const u16) -> String {
    let mut len = 0;
    unsafe {
        while *value.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(value, len))
    }
}

fn pipe_full_path(pipe_name: &str) -> Vec<u16> {
    to_wide(&format!("{PIPE_PREFIX}{pipe_name}"))
}

fn validate_pipe_name(pipe_name: &str) -> io::Result<()> {
    if pipe_name.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "pipe name must not be empty",
        ));
    }
    if pipe_name.contains(['\\', '/', '\0']) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "pipe name must not contain path separators or NUL",
        ));
    }
    let full_len = PIPE_PREFIX.encode_utf16().count() + pipe_name.encode_utf16().count();
    if full_len >= MAX_PIPE_PATH_UTF16 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "pipe name is too long; full path must be under {MAX_PIPE_PATH_UTF16} UTF-16 units"
            ),
        ));
    }
    Ok(())
}

/// Full `\\.\pipe\<name>` display path for logs and error messages.
pub fn pipe_display_name(pipe_name: &str) -> String {
    format!("{PIPE_PREFIX}{pipe_name}")
}

/// Current user's SID in string form (for example `S-1-5-21-...`).
pub fn current_user_sid_string() -> io::Result<String> {
    let mut token: HANDLE = ptr::null_mut();
    let ok = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let token = OwnedHandle::new(token)?;

    let mut needed = 0u32;
    let ok =
        unsafe { GetTokenInformation(token.raw(), TokenUser, ptr::null_mut(), 0, &mut needed) };
    if ok != 0 {
        return Err(io::Error::other(
            "GetTokenInformation returned no required size",
        ));
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() != Some(ERROR_INSUFFICIENT_BUFFER as i32) {
        return Err(error);
    }
    if needed == 0 {
        return Err(io::Error::other(
            "GetTokenInformation returned an empty token user",
        ));
    }

    // Keep the buffer 8-byte aligned for TOKEN_USER.
    let mut buffer = vec![0u64; (needed as usize).div_ceil(8)];
    let mut returned = 0u32;
    let ok = unsafe {
        GetTokenInformation(
            token.raw(),
            TokenUser,
            buffer.as_mut_ptr().cast::<c_void>(),
            needed,
            &mut returned,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let token_user = unsafe { ptr::read_unaligned(buffer.as_ptr().cast::<TOKEN_USER>()) };

    let mut raw_sid: *mut u16 = ptr::null_mut();
    if unsafe { ConvertSidToStringSidW(token_user.User.Sid, &mut raw_sid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let raw_sid = LocalWide(raw_sid);
    Ok(wide_to_string(raw_sid.0))
}

/// Default pipe name shared by `serve` and `client` for the current user.
pub fn default_pipe_name() -> String {
    let sid = current_user_sid_string().unwrap_or_else(|_| "default".to_string());
    format!("rapidocr-rs-{sid}")
}

fn new_event() -> io::Result<OwnedHandle> {
    let event = unsafe { CreateEventW(ptr::null(), 0, 0, ptr::null()) };
    OwnedHandle::new(event)
}

fn overlapped_for(event: HANDLE) -> OVERLAPPED {
    OVERLAPPED {
        hEvent: event,
        ..Default::default()
    }
}

fn timeout_millis(timeout: Option<Duration>) -> u32 {
    match timeout {
        None => INFINITE,
        Some(duration) => {
            let millis = duration.as_millis();
            if millis >= u128::from(INFINITE - 1) {
                INFINITE - 1
            } else {
                millis as u32
            }
        }
    }
}

fn create_pipe_instance(
    full_path: &[u16],
    first: bool,
    security: &SecurityDescriptor,
) -> io::Result<OwnedHandle> {
    let attributes = SECURITY_ATTRIBUTES {
        nLength: mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: security.0,
        bInheritHandle: 0,
    };
    let mut open_mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
    if first {
        open_mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    let pipe_mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
    let handle = unsafe {
        CreateNamedPipeW(
            full_path.as_ptr(),
            open_mode,
            pipe_mode,
            PIPE_UNLIMITED_INSTANCES,
            PIPE_BUFFER_BYTES,
            PIPE_BUFFER_BYTES,
            0,
            &attributes,
        )
    };
    OwnedHandle::new(handle)
}

fn wait_for_connection(handle: HANDLE) -> io::Result<()> {
    let event = new_event()?;
    let mut overlapped = overlapped_for(event.raw());
    let connected = unsafe { ConnectNamedPipe(handle, &mut overlapped) };
    if connected != 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error().map(|code| code as u32) {
        Some(ERROR_PIPE_CONNECTED) => Ok(()),
        Some(ERROR_IO_PENDING) => {
            let wait = unsafe { WaitForSingleObject(event.raw(), INFINITE) };
            if wait != WAIT_OBJECT_0 {
                let wait_error = io::Error::last_os_error();
                unsafe {
                    CancelIoEx(handle, &overlapped);
                }
                let mut ignored = 0u32;
                unsafe {
                    GetOverlappedResult(handle, &overlapped, &mut ignored, 1);
                }
                return Err(wait_error);
            }
            let mut transferred = 0u32;
            let ok = unsafe { GetOverlappedResult(handle, &overlapped, &mut transferred, 0) };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
        _ => Err(error),
    }
}

/// A listening named pipe endpoint. It always keeps one unconnected instance
/// waiting so the first instance flag rejects competing servers for its
/// lifetime.
pub(crate) struct PipeListener {
    full_path: Vec<u16>,
    security: SecurityDescriptor,
    pending: Option<OwnedHandle>,
}

// Safety: the listener uniquely owns its handles and security descriptor; the
// descriptor is only read to create new pipe instances.
unsafe impl Send for PipeListener {}

impl PipeListener {
    pub(crate) fn bind(pipe_name: &str) -> io::Result<Self> {
        validate_pipe_name(pipe_name)?;
        let security = SecurityDescriptor::owner_only()?;
        let full_path = pipe_full_path(pipe_name);
        let pending = create_pipe_instance(&full_path, true, &security)?;
        Ok(Self {
            full_path,
            security,
            pending: Some(pending),
        })
    }

    pub(crate) fn accept(&mut self) -> io::Result<LocalStream> {
        let pending = self
            .pending
            .take()
            .ok_or_else(|| io::Error::other("named pipe listener has no pending instance"))?;
        wait_for_connection(pending.raw())?;
        // Create the next unconnected instance while the connected handle is
        // still open, so named pipe ownership never lapses.
        let next = create_pipe_instance(&self.full_path, false, &self.security)?;
        self.pending = Some(next);
        LocalStream::from_handle(pending)
    }
}

/// Connected named pipe stream with per-direction operation timeouts.
pub struct LocalStream {
    handle: OwnedHandle,
    event: OwnedHandle,
    read_timeout: Cell<Option<Duration>>,
    write_timeout: Cell<Option<Duration>>,
}

// Safety: the handle is uniquely owned by this stream, duplicated handles are
// independent Win32 handles, and a stream is consumed by one connection thread.
unsafe impl Send for LocalStream {}

impl LocalStream {
    fn from_handle(handle: OwnedHandle) -> io::Result<Self> {
        let event = new_event()?;
        Ok(Self {
            handle,
            event,
            read_timeout: Cell::new(None),
            write_timeout: Cell::new(None),
        })
    }

    /// Connect to a server named pipe, waiting briefly for a busy instance.
    pub fn connect(pipe_name: &str) -> io::Result<Self> {
        validate_pipe_name(pipe_name)?;
        let full_path = pipe_full_path(pipe_name);
        let deadline = Instant::now() + CONNECT_RETRY_WINDOW;
        loop {
            let handle = unsafe {
                CreateFileW(
                    full_path.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    ptr::null(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    ptr::null_mut(),
                )
            };
            if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
                return Self::from_handle(OwnedHandle::new(handle)?);
            }
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_PIPE_BUSY as i32) || Instant::now() >= deadline {
                return Err(error);
            }
            let waited = unsafe { WaitNamedPipeW(full_path.as_ptr(), 1000) };
            if waited == 0 {
                let wait_error = io::Error::last_os_error();
                if wait_error.raw_os_error() != Some(ERROR_SEM_TIMEOUT as i32)
                    || Instant::now() >= deadline
                {
                    return Err(wait_error);
                }
            }
        }
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        let mut duplicate: HANDLE = ptr::null_mut();
        let ok = unsafe {
            DuplicateHandle(
                GetCurrentProcess(),
                self.handle.raw(),
                GetCurrentProcess(),
                &mut duplicate,
                0,
                0,
                DUPLICATE_SAME_ACCESS,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let cloned = Self::from_handle(OwnedHandle::new(duplicate)?)?;
        cloned.read_timeout.set(self.read_timeout.get());
        cloned.write_timeout.set(self.write_timeout.get());
        Ok(cloned)
    }

    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.read_timeout.set(timeout);
        Ok(())
    }

    pub fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.write_timeout.set(timeout);
        Ok(())
    }

    fn cancel_io(&self, overlapped: &mut OVERLAPPED) {
        unsafe {
            CancelIoEx(self.handle.raw(), overlapped);
        }
        let mut ignored = 0u32;
        unsafe {
            GetOverlappedResult(self.handle.raw(), overlapped, &mut ignored, 1);
        }
    }

    fn finish_overlapped(
        &self,
        overlapped: &mut OVERLAPPED,
        immediate_error: Option<io::Error>,
        timeout: u32,
    ) -> io::Result<u32> {
        if let Some(error) = immediate_error {
            if error.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
                return Err(error);
            }
            let wait = unsafe { WaitForSingleObject(self.event.raw(), timeout) };
            if wait == WAIT_TIMEOUT {
                self.cancel_io(overlapped);
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "named pipe operation timed out",
                ));
            }
            if wait != WAIT_OBJECT_0 {
                let error = io::Error::last_os_error();
                self.cancel_io(overlapped);
                return Err(error);
            }
        }
        let mut transferred = 0u32;
        let ok = unsafe { GetOverlappedResult(self.handle.raw(), overlapped, &mut transferred, 0) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(transferred)
    }
}

fn is_disconnect_error(error: &io::Error) -> bool {
    matches!(
        error.raw_os_error().map(|code| code as u32),
        Some(ERROR_BROKEN_PIPE | ERROR_PIPE_NOT_CONNECTED | ERROR_NO_DATA)
    )
}

impl Read for LocalStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let _ = unsafe { ResetEvent(self.event.raw()) };
        let mut overlapped = overlapped_for(self.event.raw());
        let len = buffer.len().min(u32::MAX as usize) as u32;
        let started = unsafe {
            ReadFile(
                self.handle.raw(),
                buffer.as_mut_ptr(),
                len,
                ptr::null_mut(),
                &mut overlapped,
            )
        };
        let immediate_error = (started == 0).then(io::Error::last_os_error);
        match self.finish_overlapped(
            &mut overlapped,
            immediate_error,
            timeout_millis(self.read_timeout.get()),
        ) {
            Ok(length) => Ok(length as usize),
            Err(error) if is_disconnect_error(&error) => Ok(0),
            Err(error) => Err(error),
        }
    }
}

impl Write for LocalStream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let _ = unsafe { ResetEvent(self.event.raw()) };
        let mut overlapped = overlapped_for(self.event.raw());
        let len = buffer.len().min(u32::MAX as usize) as u32;
        let started = unsafe {
            WriteFile(
                self.handle.raw(),
                buffer.as_ptr(),
                len,
                ptr::null_mut(),
                &mut overlapped,
            )
        };
        let immediate_error = (started == 0).then(io::Error::last_os_error);
        self.finish_overlapped(
            &mut overlapped,
            immediate_error,
            timeout_millis(self.write_timeout.get()),
        )
        .map(|written| written as usize)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::atomic::{AtomicU64, Ordering},
        thread,
        time::{SystemTime, UNIX_EPOCH},
    };

    use windows_sys::Win32::{
        Foundation::ERROR_ACCESS_DENIED,
        Security::Authorization::{ConvertStringSidToSidW, GetSecurityInfo, SE_KERNEL_OBJECT},
        Security::{
            ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, ACL_SIZE_INFORMATION, AclSizeInformation,
            DACL_SECURITY_INFORMATION, EqualSid, GetAce, GetAclInformation, PSECURITY_DESCRIPTOR,
            PSID,
        },
    };

    use super::*;

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    struct OwnedSid(PSID);

    impl Drop for OwnedSid {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    LocalFree(self.0.cast());
                }
            }
        }
    }

    fn unique_pipe_name(tag: &str) -> String {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        format!("rapidocr-rs-test-{tag}-{}-{id}-{nanos}", std::process::id())
    }

    #[test]
    fn rejects_invalid_pipe_names() {
        assert!(validate_pipe_name("").is_err());
        assert!(validate_pipe_name(r"a\b").is_err());
        assert!(validate_pipe_name("a/b").is_err());
        assert!(validate_pipe_name(&"x".repeat(260)).is_err());
        assert!(validate_pipe_name("rapidocr-rs-test").is_ok());
    }

    #[test]
    fn default_pipe_name_uses_current_user_sid() {
        let sid = current_user_sid_string().expect("current user SID");
        let name = default_pipe_name();
        assert!(
            name.contains(&sid),
            "default pipe name {name} lacks SID {sid}"
        );
        assert!(validate_pipe_name(&name).is_ok());
    }

    #[test]
    fn listener_creates_owner_only_pipe_acl() {
        let name = unique_pipe_name("acl");
        let _listener = PipeListener::bind(&name).expect("bind pipe");
        let client = LocalStream::connect(&name).expect("connect to pipe");
        let mut dacl: *mut ACL = ptr::null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
        let result = unsafe {
            GetSecurityInfo(
                client.handle.raw(),
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION,
                ptr::null_mut(),
                ptr::null_mut(),
                &mut dacl,
                ptr::null_mut(),
                &mut descriptor,
            )
        };
        assert_eq!(
            result,
            0,
            "GetSecurityInfo failed: {}",
            io::Error::from_raw_os_error(result as i32)
        );
        assert!(
            !descriptor.is_null(),
            "GetSecurityInfo returned no descriptor"
        );
        let _descriptor = SecurityDescriptor(descriptor);
        assert!(!dacl.is_null(), "pipe DACL should not be null");
        let mut acl_size = ACL_SIZE_INFORMATION {
            AceCount: 0,
            AclBytesInUse: 0,
            AclBytesFree: 0,
        };
        let ok = unsafe {
            GetAclInformation(
                dacl.cast_const(),
                (&mut acl_size as *mut ACL_SIZE_INFORMATION).cast(),
                mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
                AclSizeInformation,
            )
        };
        assert_ne!(
            ok,
            0,
            "GetAclInformation failed: {}",
            io::Error::last_os_error()
        );
        assert_eq!(acl_size.AceCount, 1, "pipe DACL must contain one ACE");
        let mut ace: *mut c_void = ptr::null_mut();
        let ok = unsafe { GetAce(dacl.cast_const(), 0, &mut ace) };
        assert_ne!(ok, 0, "GetAce failed: {}", io::Error::last_os_error());
        assert!(!ace.is_null(), "GetAce returned a null ACE");
        let header = unsafe { ptr::read_unaligned(ace.cast::<ACE_HEADER>()) };
        assert_eq!(header.AceType, 0, "ACE must be access-allowed");

        let sid_ptr = unsafe {
            ace.cast::<u8>()
                .add(mem::offset_of!(ACCESS_ALLOWED_ACE, SidStart))
                .cast::<c_void>()
        };
        let sid_text = current_user_sid_string().expect("current user SID");
        let sid_wide = to_wide(&sid_text);
        let mut current_sid: PSID = ptr::null_mut();
        let ok = unsafe { ConvertStringSidToSidW(sid_wide.as_ptr(), &mut current_sid) };
        assert_ne!(
            ok,
            0,
            "ConvertStringSidToSidW failed: {}",
            io::Error::last_os_error()
        );
        let current_sid = OwnedSid(current_sid);
        assert_ne!(
            unsafe { EqualSid(current_sid.0, sid_ptr) },
            0,
            "ACE must target the current user SID {sid_text}"
        );
    }

    #[test]
    fn second_listener_on_same_pipe_is_refused() {
        let name = unique_pipe_name("single");
        let _first = PipeListener::bind(&name).expect("first bind");
        let error = match PipeListener::bind(&name) {
            Ok(_) => panic!("second listener should be refused"),
            Err(error) => error,
        };
        assert_eq!(
            error.raw_os_error(),
            Some(ERROR_ACCESS_DENIED as i32),
            "unexpected second bind error: {error}"
        );
    }

    #[test]
    fn pipe_roundtrip_and_timeout_recovery() {
        let name = unique_pipe_name("timeout");
        let mut listener = PipeListener::bind(&name).expect("bind pipe");
        let server = thread::spawn(move || {
            let mut stream = listener.accept().expect("accept client");
            stream
                .set_read_timeout(Some(Duration::from_millis(150)))
                .expect("set read timeout");
            let mut buffer = [0u8; 4];
            let timed_out = stream.read(&mut buffer).map_err(|error| error.kind());
            stream
                .set_write_timeout(Some(Duration::from_secs(5)))
                .expect("set write timeout");
            stream.write_all(b"ok").expect("write reply");
            stream.flush().expect("flush reply");
            (stream, timed_out)
        });

        let mut client = LocalStream::connect(&name).expect("connect client");
        let (_server_stream, timed_out) = server.join().expect("server thread");
        assert_eq!(
            timed_out.expect_err("idle read should time out"),
            io::ErrorKind::TimedOut
        );
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("set client read timeout");
        let mut reply = [0u8; 2];
        client.read_exact(&mut reply).expect("read reply");
        assert_eq!(&reply, b"ok");
    }

    #[test]
    fn clones_share_pipe_and_timeouts() {
        let name = unique_pipe_name("clone");
        let mut listener = PipeListener::bind(&name).expect("bind pipe");
        let server = thread::spawn(move || {
            let stream = listener.accept().expect("accept client");
            stream
                .set_read_timeout(Some(Duration::from_millis(150)))
                .expect("set read timeout");
            let mut reader = stream.try_clone().expect("clone stream");
            let mut buffer = [0u8; 4];
            let timed_out = reader.read(&mut buffer).map_err(|error| error.kind());
            (stream, timed_out)
        });

        let client = LocalStream::connect(&name).expect("connect client");
        let mut client = client.try_clone().expect("clone client");
        let (_server_stream, timed_out) = server.join().expect("server thread");
        assert_eq!(
            timed_out.expect_err("cloned stream should inherit timeout"),
            io::ErrorKind::TimedOut
        );
        client
            .set_write_timeout(Some(Duration::from_secs(5)))
            .expect("set client write timeout");
        client.write_all(b"x").expect("write still works");
    }
}
