//! Whether Chromium can confine its pages on this Linux system without the app asking for root: through its setuid
//! helper where one is installed beside the binary, or in namespaces of the person's own where the system lets a process
//! make them. Chromium ends the app when it is told to confine and cannot, so this asks for at least what it will.
use std::ffi::CStr;

pub(crate) fn usable() -> bool {
    let (users, groups) = ids();
    ordinary(users, groups) && (helper_installed() || in_a_child(own_namespaces()))
}

/// The real, effective and saved ids of this process; root's where they cannot be read.
fn ids() -> ([libc::uid_t; 3], [libc::gid_t; 3]) {
    let (mut users, mut groups) = ([0; 3], [0; 3]);
    let [real, effective, saved] = &mut users;
    unsafe { libc::getresuid(real, effective, saved) };
    let [real, effective, saved] = &mut groups;
    unsafe { libc::getresgid(real, effective, saved) };
    (users, groups)
}

/// Told to confine as root, or as one user acting for another, Chromium ends the app whatever the system allows.
fn ordinary(users: [libc::uid_t; 3], groups: [libc::gid_t; 3]) -> bool {
    let one = |ids: [u32; 3]| ids == [ids[0]; 3];
    users[0] != 0 && one(users) && one(groups)
}

fn helper_installed() -> bool {
    use std::os::unix::fs::MetadataExt as _;
    std::env::current_exe()
        .map(|exe| exe.with_file_name("chrome-sandbox"))
        .and_then(std::fs::metadata)
        .is_ok_and(|helper| helper.uid() == 0 && helper.mode() & 0o4001 == 0o4001)
}

/// Whether `work` came true in a child of this process, which ends with it. The app has other threads, so `work` calls
/// only what is safe between a fork and an exit: it takes no lock and no memory.
fn in_a_child(work: impl FnOnce() -> bool) -> bool {
    match unsafe { libc::fork() } {
        -1 => false,
        0 => {
            let code = i32::from(!work());
            unsafe { libc::_exit(code) }
        }
        child => ended_well(child),
    }
}

fn ended_well(child: libc::pid_t) -> bool {
    let mut status = 0;
    loop {
        let ended = unsafe { libc::waitpid(child, &mut status, 0) };
        let interrupted = ended == -1
            && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted;
        if !interrupted {
            return ended == child && libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0;
        }
    }
}

/// A user, pid and network namespace of its own with this user mapped in it, and a user namespace within, as Chromium
/// makes them. A system may refuse to make the first, make it and refuse the map (Ubuntu's AppArmor from 24.04), or
/// allow no second (`user.max_user_namespaces`).
fn own_namespaces() -> impl FnOnce() -> bool {
    let (user, group) = unsafe { (libc::geteuid(), libc::getegid()) };
    let user = format!("{user} {user} 1");
    let group = format!("{group} {group} 1");
    move || {
        let apart = libc::CLONE_NEWUSER | libc::CLONE_NEWPID | libc::CLONE_NEWNET;
        let made = unsafe { libc::unshare(apart) } == 0;
        made && written(c"/proc/self/setgroups", b"deny")
            && written(c"/proc/self/gid_map", group.as_bytes())
            && written(c"/proc/self/uid_map", user.as_bytes())
            && unsafe { libc::unshare(libc::CLONE_NEWUSER) } == 0
    }
}

fn written(path: &CStr, text: &[u8]) -> bool {
    let file = unsafe { libc::open(path.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC) };
    if file < 0 {
        return false;
    }
    let wrote = unsafe { libc::write(file, text.as_ptr().cast(), text.len()) };
    unsafe { libc::close(file) };
    usize::try_from(wrote).is_ok_and(|wrote| wrote == text.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_child_answers_what_it_did_and_leaves_nothing_behind() {
        assert!(in_a_child(|| true));
        assert!(!in_a_child(|| false));
        assert!(!in_a_child(|| {
            unsafe { libc::raise(libc::SIGKILL) };
            true
        }));
        let left = unsafe { libc::waitpid(-1, std::ptr::null_mut(), libc::WNOHANG) };
        assert_eq!(left, -1, "every child was waited for");
    }

    #[test]
    fn root_is_never_confined_nor_one_user_acting_for_another() {
        assert!(ordinary([1000; 3], [1000; 3]));
        assert!(!ordinary([0; 3], [0; 3]));
        assert!(!ordinary([1000, 0, 0], [1000; 3]));
        assert!(!ordinary([1000; 3], [1000, 27, 27]));
    }

    #[test]
    fn a_map_the_system_refuses_is_not_written() {
        assert!(!written(c"/proc/self/no-such-map", b"0 0 1"));
        assert!(!written(c"/proc/version", b"0"));
    }
}
