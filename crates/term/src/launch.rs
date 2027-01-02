use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const UNSET: u64 = u64::MAX;

pub struct Launch {
    prompts: AtomicU64,
    from: AtomicU64,
    ran: AtomicBool,
}

impl Default for Launch {
    fn default() -> Self {
        Self {
            prompts: AtomicU64::new(0),
            from: AtomicU64::new(UNSET),
            ran: AtomicBool::new(false),
        }
    }
}

impl Launch {
    pub fn prompted(&self) {
        self.prompts.fetch_add(1, Ordering::SeqCst);
    }

    pub fn mark(&self) {
        let before = self.prompts.load(Ordering::SeqCst).max(1);
        self.from.store(before, Ordering::SeqCst);
        self.ran.store(false, Ordering::SeqCst);
    }

    pub fn look(&self, shell_in_front: impl FnOnce() -> Option<bool>) {
        let waiting = self.from.load(Ordering::SeqCst) != UNSET && !self.ran.load(Ordering::SeqCst);
        if waiting && shell_in_front() == Some(false) {
            self.ran.store(true, Ordering::SeqCst);
        }
    }

    pub fn ended(&self, shell_in_front: impl Fn() -> Option<bool>) -> bool {
        self.look(&shell_in_front);
        let from = self.from.load(Ordering::SeqCst);
        if from == UNSET {
            return false;
        }
        self.prompts.load(Ordering::SeqCst) > from
            || (self.ran.load(Ordering::SeqCst) && shell_in_front() == Some(true))
    }
}

#[cfg(any(target_os = "linux", test))]
fn front_of_stat(stat: &str) -> Option<bool> {
    let mut fields = stat[stat.rfind(')')? + 1..].split_whitespace();
    let group: i64 = fields.nth(2)?.parse().ok()?;
    let front: i64 = fields.nth(2)?.parse().ok()?;
    (front > 0).then_some(front == group)
}

#[cfg(target_os = "linux")]
pub fn shell_in_front(pid: u32) -> Option<bool> {
    front_of_stat(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
}

#[cfg(target_os = "macos")]
pub fn shell_in_front(pid: u32) -> Option<bool> {
    const BSD_INFO: i32 = 3;
    const WORDS: usize = 34;
    const GROUP: usize = 25;
    const FRONT: usize = 28;

    unsafe extern "C" {
        fn proc_pidinfo(pid: i32, flavor: i32, arg: u64, buffer: *mut u32, size: i32) -> i32;
    }

    let mut info = [0u32; WORDS];
    let size = std::mem::size_of_val(&info) as i32;
    let got = unsafe { proc_pidinfo(pid as i32, BSD_INFO, 0, info.as_mut_ptr(), size) };
    (got == size && info[FRONT] > 0).then(|| info[FRONT] == info[GROUP])
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn shell_in_front(_pid: u32) -> Option<bool> {
    None
}

#[cfg(test)]
mod tests {
    use super::{front_of_stat, Launch};

    #[test]
    fn a_launch_ends_when_the_next_prompt_is_drawn() {
        let none = || None;
        let launch = Launch::default();
        launch.prompted();
        assert!(!launch.ended(none));
        launch.mark();
        assert!(!launch.ended(none));
        launch.prompted();
        assert!(launch.ended(none));

        let early = Launch::default();
        early.mark();
        early.prompted();
        assert!(!early.ended(none));
        early.prompted();
        assert!(early.ended(none));
    }

    #[test]
    fn a_launch_ends_when_the_shell_takes_the_terminal_back_from_it() {
        let launch = Launch::default();
        launch.mark();
        assert!(!launch.ended(|| Some(true)));
        launch.look(|| Some(false));
        assert!(!launch.ended(|| Some(false)));
        assert!(launch.ended(|| Some(true)));
        launch.mark();
        assert!(!launch.ended(|| Some(true)));
    }

    #[test]
    fn the_front_group_of_a_terminal_is_read_from_the_process_stat() {
        assert_eq!(front_of_stat("7 (q7 ) xk) S 1 7 7 34816 7 0"), Some(true));
        assert_eq!(front_of_stat("7 (sh) S 1 7 7 34816 9 0"), Some(false));
        assert_eq!(front_of_stat("7 (sh) S 1 7 7 0 -1 0"), None);
    }
}
