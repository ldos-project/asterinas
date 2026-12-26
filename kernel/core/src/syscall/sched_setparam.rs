// SPDX-License-Identifier: MPL-2.0

use ostd::mm::VmIo;

use super::{
    SyscallReturn, sched_get_priority_max::static_to_rt, sched_getattr::access_sched_attr_with,
};
use crate::{prelude::*, sched::SchedPolicy, thread::Tid};

pub(super) fn sys_sched_setparam(tid: Tid, addr: Vaddr, ctx: &Context) -> Result<SyscallReturn> {
    if addr == 0 {
        return Err(errno!(EINVAL, "invalid user space address"));
    }

    let prio: i32 = ctx.user_space().read_val(addr)?;

    let update = |policy: &mut SchedPolicy| {
        match policy {
            SchedPolicy::RealTime { rt_prio, .. } => {
<<<<<<< HEAD
                *rt_prio = u32::try_from(prio)
                    .map_err(|_| Error::with_message(Errno::EINVAL, "invalid scheduling priority"))
                    .and_then(static_to_rt)?;
            }
            _ if prio != 0 => {
                return_errno_with_message!(Errno::EINVAL, "invalid scheduling priority")
||||||| 419483529
                *rt_prio = u8::try_from(prio)
                    .ok()
                    .and_then(|p| p.try_into().ok())
                    .ok_or_else(|| {
                        Error::with_message(Errno::EINVAL, "invalid scheduling priority")
                    })?;
            }
            _ if prio != 0 => {
                return_errno_with_message!(Errno::EINVAL, "invalid scheduling priority")
=======
                *rt_prio = u8::try_from(prio)
                    .ok()
                    .and_then(|p| p.try_into().ok())
                    .ok_or_else(|| errno!(EINVAL, "invalid scheduling priority"))?;
>>>>>>> 2912c53908ad0e910fa7659f3b4ba1cc6b1a2d0e
            }
            _ if prio != 0 => return Err(errno!(EINVAL, "invalid scheduling priority")),
            _ => {}
        }
        Ok(())
    };
    access_sched_attr_with(tid, ctx, |attr| attr.update_policy(update))?;

    Ok(SyscallReturn::Return(0))
}
