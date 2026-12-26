use std::collections::{HashMap, HashSet};

type Parents = HashMap<u32, u32>;

const SUBSYSTEM_AT: usize = 0x5c;
const WINDOWS_APP: [u8; 2] = [2, 0];

fn top(pid: u32, parents: &Parents) -> u32 {
    let mut at = pid;
    for _ in 0..parents.len() {
        match parents.get(&at) {
            Some(parent) if parents.contains_key(parent) => at = *parent,
            _ => break,
        }
    }
    at
}

fn apps_left_open(root: u32, parents: &Parents, is_app: impl Fn(u32) -> bool) -> HashSet<u32> {
    let tops: HashSet<u32> = parents.keys().map(|pid| top(*pid, parents)).collect();
    tops.into_iter()
        .filter(|pid| *pid != root && is_app(*pid))
        .collect()
}

fn outside(kept: &HashSet<u32>, parents: &Parents) -> Vec<u32> {
    parents
        .keys()
        .copied()
        .filter(|pid| !kept.contains(&top(*pid, parents)))
        .collect()
}

fn is_app_image(head: &[u8]) -> Option<bool> {
    let header = u32::from_le_bytes(head.get(0x3c..0x40)?.try_into().ok()?) as usize;
    let at = header.checked_add(SUBSYSTEM_AT)?;
    Some(head.get(at..at + 2)? == WINDOWS_APP)
}

#[cfg(windows)]
pub use windows::{resume, Job, CREATE_SUSPENDED};

#[cfg(windows)]
mod windows {
    use super::{apps_left_open, is_app_image, outside, Parents};
    use malakt_words::say;
    use std::collections::HashSet;
    use std::ffi::{c_void, OsString};
    use std::io::{Error, ErrorKind, Read, Result};
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::os::windows::process::ChildExt;
    use std::process::Child;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    type Raw = *mut c_void;

    pub const CREATE_SUSPENDED: u32 = 0x0000_0004;
    const STOPPED: u32 = 1;
    const END_WAIT: Duration = Duration::from_secs(3);
    const EACH_WAIT_MS: u32 = 100;
    const MEMBERS_MAX: usize = 4096;
    const PATH_MAX: usize = 32_768;
    const IMAGE_HEAD: u64 = 4096;

    const BASIC_PROCESS_ID_LIST: i32 = 3;
    const ERROR_NO_MORE_FILES: i32 = 18;
    const ERROR_MORE_DATA: i32 = 234;
    const SNAPSHOT_PROCESSES: u32 = 2;
    const PROCESS_TERMINATE: u32 = 0x0001;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const SYNCHRONIZE: u32 = 0x0010_0000;

    #[repr(C)]
    struct Members {
        assigned: u32,
        listed: u32,
        pids: [usize; MEMBERS_MAX],
    }

    #[repr(C)]
    struct Entry {
        size: u32,
        usage: u32,
        pid: u32,
        heap: usize,
        module: u32,
        threads: u32,
        parent: u32,
        priority: i32,
        flags: u32,
        file: [u16; 260],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> Raw;
        fn AssignProcessToJobObject(job: Raw, process: Raw) -> i32;
        fn IsProcessInJob(process: Raw, job: Raw, result: *mut i32) -> i32;
        fn QueryInformationJobObject(
            job: Raw,
            class: i32,
            info: *mut c_void,
            len: u32,
            returned: *mut u32,
        ) -> i32;
        fn TerminateJobObject(job: Raw, code: u32) -> i32;
        fn ResumeThread(thread: Raw) -> u32;
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> Raw;
        fn Process32FirstW(snapshot: Raw, entry: *mut Entry) -> i32;
        fn Process32NextW(snapshot: Raw, entry: *mut Entry) -> i32;
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Raw;
        fn QueryFullProcessImageNameW(
            process: Raw,
            flags: u32,
            name: *mut u16,
            len: *mut u32,
        ) -> i32;
        fn TerminateProcess(process: Raw, code: u32) -> i32;
        fn WaitForSingleObject(handle: Raw, milliseconds: u32) -> u32;
    }

    fn done(ok: i32) -> Result<()> {
        if ok == 0 {
            return Err(Error::last_os_error());
        }
        Ok(())
    }

    fn owned(raw: Raw) -> Result<OwnedHandle> {
        if raw.is_null() || raw.addr() == usize::MAX {
            return Err(Error::last_os_error());
        }
        Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
    }

    #[derive(Debug, Clone)]
    pub struct Job(Arc<OwnedHandle>);

    impl Job {
        pub fn holding(child: &Child) -> Result<Self> {
            let job = owned(unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) })?;
            done(unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) })?;
            Ok(Self(Arc::new(job)))
        }

        pub fn end(&self, root: u32) -> Result<()> {
            let kept = apps_left_open(root, &self.members()?, is_app);
            if kept.is_empty() {
                return done(unsafe { TerminateJobObject(self.0.as_raw_handle(), STOPPED) });
            }
            self.end_outside(&kept)
        }

        fn end_outside(&self, kept: &HashSet<u32>) -> Result<()> {
            let until = Instant::now() + END_WAIT;
            loop {
                let doomed = outside(kept, &self.members()?);
                if doomed.is_empty() {
                    return Ok(());
                }
                if Instant::now() >= until {
                    return Err(Error::new(
                        ErrorKind::TimedOut,
                        say!("{n} 個のプロセスが終わりませんでした", n = doomed.len()),
                    ));
                }
                let ending: Vec<OwnedHandle> =
                    doomed.iter().filter_map(|pid| self.end_one(*pid)).collect();
                for process in &ending {
                    unsafe { WaitForSingleObject(process.as_raw_handle(), EACH_WAIT_MS) };
                }
                if ending.is_empty() {
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }

        fn end_one(&self, pid: u32) -> Option<OwnedHandle> {
            let access = PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE;
            let process = owned(unsafe { OpenProcess(access, 0, pid) }).ok()?;
            let mut held = 0;
            done(unsafe {
                IsProcessInJob(process.as_raw_handle(), self.0.as_raw_handle(), &mut held)
            })
            .ok()?;
            if held == 0 {
                return None;
            }
            done(unsafe { TerminateProcess(process.as_raw_handle(), STOPPED) }).ok()?;
            Some(process)
        }

        fn members(&self) -> Result<Parents> {
            let mut members = Box::new(Members {
                assigned: 0,
                listed: 0,
                pids: [0; MEMBERS_MAX],
            });
            let queried = done(unsafe {
                QueryInformationJobObject(
                    self.0.as_raw_handle(),
                    BASIC_PROCESS_ID_LIST,
                    (&raw mut *members).cast(),
                    size_of::<Members>() as u32,
                    std::ptr::null_mut(),
                )
            });
            if let Err(error) = queried {
                if error.raw_os_error() != Some(ERROR_MORE_DATA) {
                    return Err(error);
                }
            }
            let held: HashSet<u32> = members.pids[..members.listed as usize]
                .iter()
                .map(|pid| *pid as u32)
                .collect();
            let mut parents = parents()?;
            parents.retain(|pid, _| held.contains(pid));
            Ok(parents)
        }
    }

    fn parents() -> Result<Parents> {
        let snapshot = owned(unsafe { CreateToolhelp32Snapshot(SNAPSHOT_PROCESSES, 0) })?;
        let mut entry: Entry = unsafe { std::mem::zeroed() };
        entry.size = size_of::<Entry>() as u32;
        let mut parents = Parents::new();
        let mut next = unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut entry) };
        while next != 0 {
            parents.insert(entry.pid, entry.parent);
            next = unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) };
        }
        let error = Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_NO_MORE_FILES) {
            return Err(error);
        }
        Ok(parents)
    }

    fn is_app(pid: u32) -> bool {
        image_head(pid)
            .ok()
            .and_then(|head| is_app_image(&head))
            .unwrap_or(true)
    }

    fn image_head(pid: u32) -> Result<Vec<u8>> {
        let process = owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) })?;
        let mut path = vec![0u16; PATH_MAX];
        let mut len = PATH_MAX as u32;
        done(unsafe {
            QueryFullProcessImageNameW(process.as_raw_handle(), 0, path.as_mut_ptr(), &mut len)
        })?;
        let path = OsString::from_wide(&path[..len as usize]);
        let mut head = Vec::new();
        std::fs::File::open(path)?
            .take(IMAGE_HEAD)
            .read_to_end(&mut head)?;
        Ok(head)
    }

    pub fn resume(child: &Child) -> Result<()> {
        if unsafe { ResumeThread(child.main_thread_handle().as_raw_handle()) } == u32::MAX {
            return Err(Error::last_os_error());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(mut pids: Vec<u32>) -> Vec<u32> {
        pids.sort_unstable();
        pids
    }

    #[test]
    fn a_stop_covers_what_the_command_started_and_what_lost_its_parent() {
        let parents = Parents::from([(10, 1), (11, 10), (12, 11), (20, 19), (21, 20)]);
        let kept = apps_left_open(10, &parents, |_| false);
        assert!(kept.is_empty());
        assert_eq!(sorted(outside(&kept, &parents)), [10, 11, 12, 20, 21]);
    }

    #[test]
    fn a_stop_keeps_an_app_the_command_opened_and_let_go_with_the_children_of_the_app() {
        let parents = Parents::from([(10, 1), (11, 10), (20, 19), (30, 29), (31, 30), (32, 31)]);
        let kept = apps_left_open(10, &parents, |pid| [11, 30, 32].contains(&pid));
        assert_eq!(kept, HashSet::from([30]));
        assert_eq!(sorted(outside(&kept, &parents)), [10, 11, 20]);
        let later = Parents::from([(13, 11), (30, 29), (31, 30), (33, 30)]);
        assert_eq!(outside(&kept, &later), [13]);
    }

    #[test]
    fn an_image_tells_an_app_from_a_console_program() {
        let image = |subsystem: u8| {
            let mut head = vec![0u8; 0x200];
            head[0x3c] = 0x80;
            head[0x80 + SUBSYSTEM_AT] = subsystem;
            head
        };
        assert_eq!(is_app_image(&image(2)), Some(true));
        assert_eq!(is_app_image(&image(3)), Some(false));
    }
}
