use std::{
    collections::BTreeMap,
    env,
    ffi::OsStr,
    fs::OpenOptions,
    io,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle, RawHandle},
        process::ExitStatusExt,
    },
    process::{Command, ExitStatus},
    ptr,
};
use windows_sys::Win32::{
    Foundation::{
        DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE_FLAG_INHERIT, SetHandleInformation,
        WAIT_OBJECT_0, WAIT_TIMEOUT,
    },
    System::{
        JobObjects::{
            CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject, TerminateJobObject,
        },
        Threading::{
            CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
            DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess,
            GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList,
            LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
            PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
            STARTUPINFOEXW, UpdateProcThreadAttribute, WaitForSingleObject,
        },
    },
};

pub(crate) struct JobChild {
    process: OwnedHandle,
    job: OwnedHandle,
    pid: u32,
}

impl JobChild {
    pub(crate) fn spawn(command: &Command, inherited: &[BorrowedHandle<'_>]) -> io::Result<Self> {
        let executable = wide(command.get_program())?;
        let mut command_line = Vec::new();
        for argument in std::iter::once(command.get_program()).chain(command.get_args()) {
            if !command_line.is_empty() {
                command_line.push(b' ' as u16);
            }
            append_quoted(&mut command_line, argument)?;
        }
        command_line.push(0);
        let directory = command
            .get_current_dir()
            .map(|dir| wide(dir.as_os_str()))
            .transpose()?;
        let environment = environment(command)?;
        let null = OpenOptions::new().read(true).write(true).open("NUL")?;
        let mut handles = vec![null.as_raw_handle()];
        handles.extend(inherited.iter().map(AsRawHandle::as_raw_handle));

        // SAFETY: null arguments create an unnamed, non-inheritable job handle.
        let job = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the successful call returned a new handle.
        let job = unsafe { OwnedHandle::from_raw_handle(job) };
        Self::set_limits(&job, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)?;

        let jobs = [job.as_raw_handle()];
        let attributes = Attributes::new()?;
        // Put the child in the job before its first instruction, and inherit only the specified handles.
        attributes.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;
        let inheritable = InheritableHandles::set(&handles)?;
        attributes.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &handles)?;
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = std::mem::size_of_val(&startup) as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = null.as_raw_handle();
        startup.StartupInfo.hStdOutput = null.as_raw_handle();
        startup.StartupInfo.hStdError = null.as_raw_handle();
        startup.lpAttributeList = attributes.ptr;
        let mut info = PROCESS_INFORMATION::default();
        // SAFETY: all strings are terminated, the buffers and handles outlive the call.
        let created = unsafe {
            CreateProcessW(
                executable.as_ptr(),
                command_line.as_mut_ptr(),
                ptr::null(),
                ptr::null(),
                1,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW,
                environment.as_ptr().cast(),
                directory.as_ref().map_or(ptr::null(), |dir| dir.as_ptr()),
                &startup.StartupInfo,
                &mut info,
            )
        };
        let error = (created == 0).then(io::Error::last_os_error);
        drop(inheritable);
        if let Some(error) = error {
            return Err(error);
        }
        // SAFETY: CreateProcessW gave us ownership of the two handles.
        let (process, _thread) = unsafe {
            (
                OwnedHandle::from_raw_handle(info.hProcess),
                OwnedHandle::from_raw_handle(info.hThread),
            )
        };
        Ok(Self {
            process,
            job,
            pid: info.dwProcessId,
        })
    }

    fn set_limits(job: &OwnedHandle, flags: u32) -> io::Result<()> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = flags;
        // SAFETY: job and the initialized limits live through the call.
        let ok = unsafe {
            SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                ptr::from_ref(&limits).cast(),
                std::mem::size_of_val(&limits) as u32,
            )
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    pub(super) fn leave_running(&self) -> io::Result<()> {
        let mut remote = ptr::null_mut();
        // SAFETY: Node owns the duplicate after this call, keeping the job alive during handoff.
        let ok = unsafe {
            DuplicateHandle(
                GetCurrentProcess(),
                self.job.as_raw_handle(),
                self.process.as_raw_handle(),
                &mut remote,
                0,
                0,
                DUPLICATE_SAME_ACCESS,
            )
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    pub(super) fn into_handles(self) -> (OwnedHandle, OwnedHandle) {
        (self.process, self.job)
    }

    pub(crate) fn id(&self) -> u32 {
        self.pid
    }

    pub(crate) fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.wait_for(0)
    }

    pub(crate) fn wait(&self) -> io::Result<()> {
        self.wait_for(INFINITE).map(|_| ())
    }

    fn wait_for(&self, timeout: u32) -> io::Result<Option<ExitStatus>> {
        let process = self.process.as_raw_handle();
        // SAFETY: the process handle is owned by self.
        match unsafe { WaitForSingleObject(process, timeout) } {
            WAIT_TIMEOUT => Ok(None),
            WAIT_OBJECT_0 => {
                let mut code = 0;
                // SAFETY: code is a writable DWORD and the handle is still open.
                if unsafe { GetExitCodeProcess(process, &mut code) } == 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(Some(ExitStatus::from_raw(code)))
            }
            _ => Err(io::Error::last_os_error()),
        }
    }

    pub(crate) fn kill(&self) -> io::Result<()> {
        // SAFETY: self owns the job handle.
        if unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

struct InheritableHandles<'a>(&'a [RawHandle]);

impl<'a> InheritableHandles<'a> {
    fn set(handles: &'a [RawHandle]) -> io::Result<Self> {
        for (index, &handle) in handles.iter().enumerate() {
            // SAFETY: the caller keeps all handles alive until process creation returns.
            if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) }
                == 0
            {
                let error = io::Error::last_os_error();
                drop(Self(&handles[..index]));
                return Err(error);
            }
        }
        Ok(Self(handles))
    }
}

impl Drop for InheritableHandles<'_> {
    fn drop(&mut self) {
        for &handle in self.0 {
            // SAFETY: the handles still belong to this call's input and pipe owners.
            unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) };
        }
    }
}

struct Attributes {
    _buffer: Vec<usize>,
    ptr: LPPROC_THREAD_ATTRIBUTE_LIST,
}

impl Attributes {
    fn new() -> io::Result<Self> {
        let mut size = 0;
        // SAFETY: a null buffer asks for the needed size.
        unsafe { InitializeProcThreadAttributeList(ptr::null_mut(), 2, 0, &mut size) };
        let mut buffer = vec![0usize; size.div_ceil(std::mem::size_of::<usize>())];
        let ptr = buffer.as_mut_ptr().cast();
        // SAFETY: buffer is aligned and at least size bytes long.
        if unsafe { InitializeProcThreadAttributeList(ptr, 2, 0, &mut size) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            _buffer: buffer,
            ptr,
        })
    }

    fn set(&self, attribute: u32, handles: &[std::os::windows::io::RawHandle]) -> io::Result<()> {
        // SAFETY: both callers keep the handle arrays alive until after this list is deleted.
        let ok = unsafe {
            UpdateProcThreadAttribute(
                self.ptr,
                0,
                attribute as usize,
                handles.as_ptr().cast(),
                std::mem::size_of_val(handles),
                ptr::null_mut(),
                ptr::null(),
            )
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: the initialized list still points into _buffer.
        unsafe { DeleteProcThreadAttributeList(self.ptr) };
    }
}

fn wide(value: &OsStr) -> io::Result<Vec<u16>> {
    let encoded = value.encode_wide().chain([0]).collect::<Vec<_>>();
    if encoded[..encoded.len() - 1].contains(&0) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "embedded NUL"));
    }
    Ok(encoded)
}

fn append_quoted(line: &mut Vec<u16>, value: &OsStr) -> io::Result<()> {
    const QUOTE: u16 = b'"' as u16;
    const SLASH: u16 = b'\\' as u16;
    line.push(QUOTE);
    let mut slashes = 0;
    for unit in wide(value)? {
        if unit == SLASH {
            slashes += 1;
            continue;
        }
        match unit {
            0 => line.extend(std::iter::repeat_n(SLASH, slashes * 2)),
            QUOTE => {
                line.extend(std::iter::repeat_n(SLASH, slashes * 2 + 1));
                line.push(QUOTE);
            }
            _ => {
                line.extend(std::iter::repeat_n(SLASH, slashes));
                line.push(unit);
            }
        }
        slashes = 0;
    }
    line.push(QUOTE);
    Ok(())
}

fn environment(command: &Command) -> io::Result<Vec<u16>> {
    let mut entries: BTreeMap<_, _> = env::vars_os()
        .map(|(key, value)| (key.to_ascii_uppercase(), (key, value)))
        .collect();
    for (key, value) in command.get_envs() {
        if let Some(value) = value {
            entries.insert(key.to_ascii_uppercase(), (key.to_owned(), value.to_owned()));
        } else {
            entries.remove(&key.to_ascii_uppercase());
        }
    }
    let mut block = Vec::new();
    for (mut key, value) in entries.into_values() {
        key.push("=");
        key.push(value);
        block.extend(wide(&key)?);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    Ok(block)
}
