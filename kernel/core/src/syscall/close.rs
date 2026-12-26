// SPDX-License-Identifier: MPL-2.0

use bitflags::bitflags;
#[cfg(not(baseline_asterinas))]
use ostd::orpc::oqueue::OQueue;

use super::SyscallReturn;
#[cfg(not(baseline_asterinas))]
use crate::time::clocks::MonotonicRawClock;
use crate::{
    fs::file::file_table::{FdFlags, RawFileDesc},
    prelude::*,
    process::ContextUnshareAdminApi,
};

bitflags! {
    #[derive(Clone, Copy, Debug)]
    struct CloseRangeFlags: u32 {
        const UNSHARE = 1 << 1;
        const CLOEXEC = 1 << 2;
    }
}

pub(super) fn sys_close(raw_fd: RawFileDesc, ctx: &Context) -> Result<SyscallReturn> {
    debug!("raw_fd = {}", raw_fd);

    let fd = raw_fd.try_into()?;
    let closed_file = {
        let file_table = ctx.thread_local.borrow_file_table();
<<<<<<< HEAD
        let mut file_table_locked = file_table.unwrap().write();
        let file = file_table_locked.get_file(fd)?;

        if file.as_socket_or_err().is_ok() {
            #[cfg(not(baseline_asterinas))]
            super::oqueue::get_socket_oqueue().produce_ref(
                &super::oqueue::SocketOQueueMessage {
                    fd,
                    is_close: 1,
                    timestamp: MonotonicRawClock::get().read_time(),
                },
            )?;
        }

||||||| 419483529
        let mut file_table_locked = file_table.unwrap().write();
        let _ = file_table_locked.get_file(fd)?;
=======
        let mut file_table_locked = file_table.write();
        let _ = file_table_locked.get_file(fd)?;
>>>>>>> 2912c53908ad0e910fa7659f3b4ba1cc6b1a2d0e
        file_table_locked.close_file(fd).unwrap()
    };

    // Cleanup work needs to be done in the `Drop` impl.
    //
    // We don't mind the races between closing the file descriptor and using the file descriptor,
    // because such races are explicitly allowed in the man pages. See the "Multithreaded processes
    // and close()" section in <https://man7.org/linux/man-pages/man2/close.2.html>.
    drop(closed_file);

    // Linux has error codes for the close() system call for diagnostic and remedial purposes, but
    // only for a small subset of file systems such as NFS. We currently have no support for such
    // file systems, so it's fine to just return zero.
    //
    // For details, see the discussion at <https://github.com/asterinas/asterinas/issues/506> and
    // the "Dealing with error returns from close()" section at
    // <https://man7.org/linux/man-pages/man2/close.2.html>.
    Ok(SyscallReturn::Return(0))
}

pub(super) fn sys_close_range(
    first: u32,
    last: u32,
    raw_flags: u32,
    ctx: &Context,
) -> Result<SyscallReturn> {
    debug!("first = {}, last = {}, flags = {}", first, last, raw_flags);

    if last < first {
        return Err(errno!(EINVAL, "the range to close is invalid"));
    }

    let flags = CloseRangeFlags::from_bits(raw_flags)
        .ok_or_else(|| errno!(EINVAL, "invalid close_range flags"))?;

    if flags.contains(CloseRangeFlags::UNSHARE) {
        // FIXME: While directly invoking `unshare_files` is logically correct,
        // it might not be the most efficient approach.
        // `unshare_files` clones the entire file table by duplicating all its entries.
        // However, in the context of `close_range`,
        // cloning files that are about to be closed is unnecessary overhead.
        ctx.unshare_files();
    }

    let file_table = ctx.thread_local.borrow_file_table();

    let mut files_to_drop = Vec::new();

    {
        let mut file_table_locked = file_table.write();

        let table_len = file_table_locked.len() as u32;
        if first >= table_len {
            return Ok(SyscallReturn::Return(0));
        }
        let actual_last = last.min(table_len - 1);

        for fd in first..=actual_last {
            // This is a valid FD as it is smaller than `file_table_locked.len()`.
            let fd = fd.cast_signed().try_into().unwrap();

            if flags.contains(CloseRangeFlags::CLOEXEC) {
                if let Ok(entry) = file_table_locked.get_entry_mut(fd) {
                    entry.set_flags(entry.flags() | FdFlags::CLOEXEC);
                }
            } else if let Some(file) = file_table_locked.close_file(fd) {
                files_to_drop.push(file);
            }
        }
    }

    drop(files_to_drop);

    Ok(SyscallReturn::Return(0))
}
