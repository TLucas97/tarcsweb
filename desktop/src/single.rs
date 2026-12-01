// One native client per server: a second start asks the running one to come forward.
use async_channel::Receiver;

#[cfg(target_os = "linux")]
mod restart {
    use std::{
        env, io, os::unix::process::CommandExt, path::PathBuf, process::Command, sync::OnceLock,
    };

    static EXECUTABLE: OnceLock<io::Result<PathBuf>> = OnceLock::new();

    pub(crate) fn remember_executable() {
        // Cargo can replace the inode that /proc/self/exe points to while we are running.
        let _ = EXECUTABLE.get_or_init(env::current_exe);
    }

    pub(crate) fn relaunch() -> io::Error {
        let executable = match EXECUTABLE.get_or_init(env::current_exe) {
            Ok(path) => path,
            Err(error) => return io::Error::other(error.to_string()),
        };
        let mut args = env::args_os();
        let mut command = Command::new(executable);
        if let Some(arg0) = args.next() {
            command.arg0(arg0);
        }
        // UnixListener is close-on-exec, so a failed exec leaves this instance reachable.
        command.args(args).exec()
    }
}

#[cfg(target_os = "linux")]
pub(crate) use restart::{relaunch, remember_executable};

pub(crate) enum Claim {
    // This process is the client; the receiver yields the switch gen of each forwarded start (0: none).
    First(Receiver<u64>),
    Forwarded,
    Unavailable,
}

// The switch that started this process, from TARCSWEB_ENGINE_GEN; 0 when it was not a switch.
pub(crate) fn engine_gen() -> u64 {
    std::env::var("TARCSWEB_ENGINE_GEN")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(0)
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
fn server_key() -> String {
    // Keyed by the server the client attaches to, so a scratch server gets its own client.
    std::env::var("TARCSWEB_WS_URL")
        .ok()
        .and_then(|url| {
            url.rsplit(':')
                .next()
                .map(|tail| tail.trim_end_matches("/ws").to_owned())
        })
        .or_else(|| std::env::var("TARCSWEB_SERVER_PORT").ok())
        .filter(|key| key.chars().all(|c| c.is_ascii_digit()))
        .unwrap_or_else(|| "default".into())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn claim() -> Claim {
    use std::{
        io::Write,
        os::unix::net::{UnixListener, UnixStream},
    };

    #[cfg(target_os = "linux")]
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty()) else {
        return Claim::Unavailable;
    };
    #[cfg(target_os = "macos")]
    let dir = {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        let mut path = [0_u8; 1024];
        // SAFETY: path is a writable buffer with the supplied length.
        let len = unsafe {
            libc::confstr(
                libc::_CS_DARWIN_USER_TEMP_DIR,
                path.as_mut_ptr().cast(),
                path.len(),
            )
        };
        if len == 0 || len > path.len() {
            return Claim::Unavailable;
        }
        std::path::PathBuf::from(OsStr::from_bytes(&path[..len - 1]))
    };
    let path =
        std::path::PathBuf::from(dir).join(format!("tarcsweb-desktop-{}.sock", server_key()));
    let forward = || {
        UnixStream::connect(&path)
            .is_ok_and(|mut stream| writeln!(stream, "focus {}", engine_gen()).is_ok())
    };
    #[cfg(target_os = "macos")]
    let lock = {
        use std::{
            fs::OpenOptions,
            os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
        };
        let Ok(lock) = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(path.with_extension("lock"))
        else {
            return Claim::Unavailable;
        };
        // SAFETY: the owned file keeps the lock descriptor alive.
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            for _ in 0..20 {
                if forward() {
                    return Claim::Forwarded;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            return Claim::Unavailable;
        }
        lock
    };
    if forward() {
        return Claim::Forwarded;
    }
    let _ = std::fs::remove_file(&path);
    let Ok(listener) = UnixListener::bind(&path) else {
        return Claim::Unavailable;
    };
    let (send, receive) = async_channel::unbounded();
    std::thread::spawn(move || {
        #[cfg(target_os = "macos")]
        let _lock = lock;
        for stream in listener.incoming().flatten() {
            #[cfg(target_os = "macos")]
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(1)));
            if send.send_blocking(read_generation(stream)).is_err() {
                break;
            }
        }
    });
    Claim::First(receive)
}

#[cfg(windows)]
pub(crate) use windows::claim;

#[cfg(windows)]
mod windows {
    use super::{Claim, engine_gen, server_key};
    use std::{
        fs::{File, OpenOptions},
        hash::{DefaultHasher, Hash, Hasher},
        io::{Read, Write},
        mem::size_of,
        os::windows::{
            fs::OpenOptionsExt,
            io::{AsRawHandle, FromRawHandle, OwnedHandle},
        },
        ptr,
        time::{Duration, Instant},
    };
    use windows_sys::Win32::{
        Foundation::{
            ERROR_NO_DATA, ERROR_PIPE_CONNECTED, GENERIC_ALL, HANDLE, INVALID_HANDLE_VALUE,
        },
        Security::{
            ACCESS_ALLOWED_ACE, ACL, ACL_REVISION, AddAccessAllowedAce, EqualSid, GetLengthSid,
            GetTokenInformation, InitializeAcl, InitializeSecurityDescriptor, PSID,
            SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR, SECURITY_MAX_SID_SIZE,
            SetSecurityDescriptorDacl, SetSecurityDescriptorOwner, TOKEN_QUERY, TOKEN_USER,
            TokenUser,
        },
        Storage::FileSystem::{
            FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_ANONYMOUS,
        },
        System::{
            Pipes::{
                ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe,
                GetNamedPipeServerProcessId, PIPE_NOWAIT, PIPE_REJECT_REMOTE_CLIENTS, PIPE_WAIT,
                SetNamedPipeHandleState,
            },
            RemoteDesktop::ProcessIdToSessionId,
            Threading::{
                GetCurrentProcess, OpenProcess, OpenProcessToken,
                PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
        },
        UI::WindowsAndMessaging::AllowSetForegroundWindow,
    };

    const ACK: [u8; 1] = [1];
    const TIMEOUT: Duration = Duration::from_millis(500);

    pub(crate) fn claim() -> Claim {
        // SAFETY: the pseudo-handle belongs to this process and must not be closed.
        let current = unsafe { GetCurrentProcess() };
        let Some(user) = UserSid::of(current) else {
            return Claim::Unavailable;
        };
        let mut session = 0;
        // SAFETY: session is a writable DWORD.
        if unsafe { ProcessIdToSessionId(std::process::id(), &mut session) } == 0 {
            return Claim::Unavailable;
        }
        let mut hasher = DefaultHasher::new();
        // SAFETY: the token buffer owns the valid SID returned by GetTokenInformation.
        unsafe {
            std::slice::from_raw_parts(
                user.as_ptr().cast::<u8>(),
                GetLengthSid(user.as_ptr()) as usize,
            )
            .hash(&mut hasher);
        }
        let name = format!(
            r"\\.\pipe\tarcsweb-desktop-{session}-{:x}-{}",
            hasher.finish(),
            server_key()
        );
        let Some(handle) = create_pipe(&name, &user) else {
            return Claim::Unavailable;
        };
        if handle == INVALID_HANDLE_VALUE {
            return forward(&name, current, &user);
        }

        // SAFETY: CreateNamedPipeW returned a new handle owned by this process.
        let mut pipe = unsafe { File::from_raw_handle(handle) };
        let (send, receive) = async_channel::unbounded();
        std::thread::spawn(move || {
            loop {
                let handle = pipe.as_raw_handle();
                if !set_wait_mode(&pipe, PIPE_WAIT) {
                    break;
                }
                // SAFETY: the pipe is synchronous and stays open through both calls.
                if unsafe { ConnectNamedPipe(handle, ptr::null_mut()) } == 0 {
                    match std::io::Error::last_os_error()
                        .raw_os_error()
                        .map(|code| code as u32)
                    {
                        Some(ERROR_PIPE_CONNECTED) => {}
                        Some(ERROR_NO_DATA) => {
                            unsafe { DisconnectNamedPipe(handle) };
                            continue;
                        }
                        _ => break,
                    }
                }

                if set_wait_mode(&pipe, PIPE_NOWAIT)
                    && let Some(generation) = read_timeout(&mut pipe).map(u64::from_le_bytes)
                    && send.send_blocking(generation).is_ok()
                    && pipe.write_all(&ACK).is_ok()
                {
                    // Give the client time to read the ACK before disconnecting.
                    let _ = read_timeout::<1>(&mut pipe);
                }
                // SAFETY: disconnect resets the same owned server handle for the next client.
                unsafe { DisconnectNamedPipe(handle) };
                if send.is_closed() {
                    break;
                }
            }
        });
        Claim::First(receive)
    }

    fn create_pipe(name: &str, user: &UserSid) -> Option<HANDLE> {
        const ACL_BYTES: usize = size_of::<ACL>() + size_of::<ACCESS_ALLOWED_ACE>()
            - size_of::<u32>()
            + SECURITY_MAX_SID_SIZE as usize;
        let mut storage = [0_u32; ACL_BYTES.div_ceil(size_of::<u32>())];
        let acl = storage.as_mut_ptr().cast::<ACL>();
        let mut descriptor = SECURITY_DESCRIPTOR::default();
        let security = ptr::from_mut(&mut descriptor).cast();
        // SAFETY: the SID and aligned ACL/descriptor buffers outlive CreateNamedPipeW.
        unsafe {
            if InitializeAcl(acl, size_of_val(&storage) as u32, ACL_REVISION) == 0
                || AddAccessAllowedAce(acl, ACL_REVISION, GENERIC_ALL, user.as_ptr()) == 0
                || InitializeSecurityDescriptor(security, 1) == 0
                || SetSecurityDescriptorOwner(security, user.as_ptr(), 0) == 0
                || SetSecurityDescriptorDacl(security, 1, acl, 0) == 0
            {
                return None;
            }
            let attrs = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: security,
                bInheritHandle: 0,
            };
            let wide = name.encode_utf16().chain([0]).collect::<Vec<_>>();
            Some(CreateNamedPipeW(
                wide.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_REJECT_REMOTE_CLIENTS,
                1,
                128,
                128,
                0,
                &attrs,
            ))
        }
    }

    fn forward(name: &str, current: HANDLE, user: &UserSid) -> Claim {
        let Some(image) = process_image(current) else {
            return Claim::Unavailable;
        };
        for _ in 0..20 {
            if let Ok(mut pipe) = OpenOptions::new()
                .read(true)
                .write(true)
                .share_mode(0)
                .security_qos_flags(SECURITY_ANONYMOUS)
                .open(name)
            {
                let mut pid = 0;
                // SAFETY: the pipe is open and pid is writable.
                if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) } == 0 {
                    return Claim::Unavailable;
                }
                // SAFETY: OpenProcess returns an owned handle or null.
                let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
                if handle.is_null() {
                    return Claim::Unavailable;
                }
                // SAFETY: OpenProcess succeeded and transferred ownership.
                let peer = unsafe { OwnedHandle::from_raw_handle(handle) };
                if !UserSid::of(peer.as_raw_handle()).is_some_and(|sid| {
                    // SAFETY: both buffers own the valid SIDs.
                    unsafe { EqualSid(sid.as_ptr(), user.as_ptr()) != 0 }
                }) || process_image(peer.as_raw_handle()).as_ref() != Some(&image)
                {
                    return Claim::Unavailable;
                }
                // SAFETY: pid is the verified server process.
                unsafe { AllowSetForegroundWindow(pid) };
                return if set_wait_mode(&pipe, PIPE_NOWAIT)
                    && pipe.write_all(&engine_gen().to_le_bytes()).is_ok()
                    && read_timeout(&mut pipe) == Some(ACK)
                {
                    Claim::Forwarded
                } else {
                    Claim::Unavailable
                };
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Claim::Unavailable
    }

    fn set_wait_mode(pipe: &File, mode: u32) -> bool {
        // SAFETY: the pipe handle is open and mode lives through the call.
        (unsafe { SetNamedPipeHandleState(pipe.as_raw_handle(), &mode, ptr::null(), ptr::null()) })
            != 0
    }

    fn read_timeout<const N: usize>(pipe: &mut File) -> Option<[u8; N]> {
        let deadline = Instant::now() + TIMEOUT;
        let mut data = [0; N];
        let mut read = 0;
        while Instant::now() < deadline {
            match pipe.read(&mut data[read..]) {
                Ok(0) => return None,
                Ok(bytes) => {
                    read += bytes;
                    if read == N {
                        return Some(data);
                    }
                }
                Err(error) if error.raw_os_error() == Some(ERROR_NO_DATA as i32) => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(_) => return None,
            }
        }
        None
    }

    fn process_image(process: HANDLE) -> Option<Vec<u16>> {
        let mut path = vec![0_u16; 32_768];
        let mut len = path.len() as u32;
        // SAFETY: the process handle is live and path and len are writable.
        if unsafe { QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut len) } == 0 {
            return None;
        }
        path.truncate(len as usize);
        Some(path)
    }

    struct UserSid(Vec<usize>);

    impl UserSid {
        fn of(process: HANDLE) -> Option<Self> {
            let mut token = ptr::null_mut();
            // SAFETY: the process handle is live and token is a writable handle output.
            if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
                return None;
            }
            // SAFETY: OpenProcessToken returned an owned handle.
            let token = unsafe { OwnedHandle::from_raw_handle(token) };
            let mut buffer = vec![
                0_usize;
                (size_of::<TOKEN_USER>() + SECURITY_MAX_SID_SIZE as usize)
                    .div_ceil(size_of::<usize>())
            ];
            let mut len = 0;
            // SAFETY: buffer is aligned for TOKEN_USER and large enough for the SID.
            let ok = unsafe {
                GetTokenInformation(
                    token.as_raw_handle(),
                    TokenUser,
                    buffer.as_mut_ptr().cast(),
                    size_of_val(buffer.as_slice()) as u32,
                    &mut len,
                )
            };
            (ok != 0).then_some(Self(buffer))
        }

        fn as_ptr(&self) -> PSID {
            // SAFETY: GetTokenInformation initialized the aligned TOKEN_USER in this buffer.
            unsafe { (*self.0.as_ptr().cast::<TOKEN_USER>()).User.Sid }
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn read_generation(stream: impl std::io::Read) -> u64 {
    use std::io::{BufRead, BufReader};
    let mut line = String::new();
    let _ = BufReader::new(stream).read_line(&mut line);
    line.strip_prefix("focus ")
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(0)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub(crate) fn claim() -> Claim {
    Claim::Unavailable
}
