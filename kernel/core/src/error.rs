// SPDX-License-Identifier: MPL-2.0

<<<<<<< HEAD
use alloc::{boxed::Box, format};

||||||| 419483529
=======
use core::panic::Location;

>>>>>>> 2912c53908ad0e910fa7659f3b4ba1cc6b1a2d0e
use int_to_c_enum::TryFromInt;
#[cfg(not(baseline_asterinas))]
use ostd::orpc::oqueue::{DefaultProjection, OQueueError};
#[cfg(not(baseline_asterinas))]
use ostd::stack_info::StackInfoDefaultProjection;
use ostd::{ostd_error, stack_info::StackInfo};
use snafu::Snafu;

/// Error number.
///
/// This should match the Linux error numbers as defined in `errno.h` and similar.
#[repr(i32)]
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, TryFromInt)]
pub enum Errno {
    /// Operation not permitted
    EPERM = 1,
    /// No such file or directory
    ENOENT = 2,
    /// No such process
    ESRCH = 3,
    /// Interrupted system call
    EINTR = 4,
    /// I/O error
    EIO = 5,
    /// No such device or address
    ENXIO = 6,
    /// Argument list too long
    E2BIG = 7,
    /// Exec format error
    ENOEXEC = 8,
    /// Bad file number
    EBADF = 9,
    /// No child processes
    ECHILD = 10,
    /// Try again
    EAGAIN = 11,
    /// Out of memory
    ENOMEM = 12,
    /// Permission denied
    EACCES = 13,
    /// Bad address
    EFAULT = 14,
    /// Block device required
    ENOTBLK = 15,
    /// Device or resource busy
    EBUSY = 16,
    /// File exists
    EEXIST = 17,
    /// Cross-device link
    EXDEV = 18,
    /// No such device
    ENODEV = 19,
    /// Not a directory
    ENOTDIR = 20,
    /// Is a directory
    EISDIR = 21,
    /// Invalid argument
    EINVAL = 22,
    /// File table overflow
    ENFILE = 23,
    /// Too many open files
    EMFILE = 24,
    /// Not a typewriter
    ENOTTY = 25,
    /// Text file busy
    ETXTBSY = 26,
    /// File too large
    EFBIG = 27,
    /// No space left on device
    ENOSPC = 28,
    /// Illegal seek
    ESPIPE = 29,
    /// Read-only file system
    EROFS = 30,
    /// Too many links
    EMLINK = 31,
    /// Broken pipe
    EPIPE = 32,
    /// Math argument out of domain of func
    EDOM = 33,
    /// Math result not representable
    ERANGE = 34,

    /// Resource deadlock would occur
    EDEADLK = 35,
    /// File name too long
    ENAMETOOLONG = 36,
    /// No record locks available
    ENOLCK = 37,
    /*
     * This error code is special: arch syscall entry code will return
     * -ENOSYS if users try to call a syscall that doesn't exist.  To keep
     * failures of syscalls that really do exist distinguishable from
     * failures due to attempts to use a nonexistent syscall, syscall
     * implementations should refrain from returning -ENOSYS.
     */
    /// Invalid system call number
    ENOSYS = 38,
    /// Directory not empty
    ENOTEMPTY = 39,
    /// Too many symbolic links encountered
    ELOOP = 40,
    // EWOULDBLOCK	EAGAIN	/* Operation would block */
    /// No message of desired type
    ENOMSG = 42,
    /// Identifier removed
    EIDRM = 43,
    /// Channel number out of range
    ECHRNG = 44,
    /// Level 2 not synchronized
    EL2NSYNC = 45,
    /// Level 3 halted
    EL3HLT = 46,
    /// Level 3 reset
    EL3RST = 47,
    /// Link number out of range
    ELNRNG = 48,
    /// Protocol driver not attached
    EUNATCH = 49,
    /// No CSI structure available
    ENOCSI = 50,
    /// Level 2 halted
    EL2HLT = 51,
    /// Invalid exchange
    EBADE = 52,
    /// Invalid request descriptor
    EBADR = 53,
    /// Exchange full
    EXFULL = 54,
    /// No anode
    ENOANO = 55,
    /// Invalid request code
    EBADRQC = 56,
    /// Invalid slot
    EBADSLT = 57,
    // EDEADLOCK	EDEADLK
    /// Bad font file format
    EBFONT = 59,
    /// Device not a stream
    ENOSTR = 60,
    /// No data available
    ENODATA = 61,
    /// Timer expired
    ETIME = 62,
    /// Out of streams resources
    ENOSR = 63,
    /// Machine is not on the network
    ENONET = 64,
    /// Package not installed
    ENOPKG = 65,
    /// Object is remote
    EREMOTE = 66,
    /// Link has been severed
    ENOLINK = 67,
    /// Advertise error
    EADV = 68,
    /// Srmount error
    ESRMNT = 69,
    /// Communication error on send
    ECOMM = 70,
    /// Protocol error
    EPROTO = 71,
    /// Multihop attempted
    EMULTIHOP = 72,
    /// RFS specific error
    EDOTDOT = 73,
    /// Not a data message
    EBADMSG = 74,
    /// Value too large for defined data type
    EOVERFLOW = 75,
    /// Name not unique on network
    ENOTUNIQ = 76,
    /// File descriptor in bad state
    EBADFD = 77,
    /// Remote address changed
    EREMCHG = 78,
    /// Can not access a needed shared library
    ELIBACC = 79,
    /// Accessing a corrupted shared library
    ELIBBAD = 80,
    /// .lib section in a.out corrupted
    ELIBSCN = 81,
    /// Attempting to link in too many shared libraries
    ELIBMAX = 82,
    /// Cannot exec a shared library directly
    ELIBEXEC = 83,
    /// Illegal byte sequence
    EILSEQ = 84,
    /// Interrupted system call should be restarted
    ERESTART = 85,
    /// Streams pipe error
    ESTRPIPE = 86,
    /// Too many users
    EUSERS = 87,
    /// Socket operation on non-socket
    ENOTSOCK = 88,
    /// Destination address required
    EDESTADDRREQ = 89,
    /// Message too long
    EMSGSIZE = 90,
    /// Protocol wrong type for socket
    EPROTOTYPE = 91,
    /// Protocol not available
    ENOPROTOOPT = 92,
    /// Protocol not supported
    EPROTONOSUPPORT = 93,
    /// Socket type not supported
    ESOCKTNOSUPPORT = 94,
    /// Operation not supported on transport endpoint
    EOPNOTSUPP = 95,
    /// Protocol family not supported
    EPFNOSUPPORT = 96,
    /// Address family not supported by protocol
    EAFNOSUPPORT = 97,
    /// Address already in use
    EADDRINUSE = 98,
    /// Cannot assign requested address
    EADDRNOTAVAIL = 99,
    /// Network is down
    ENETDOWN = 100,
    /// Network is unreachable
    ENETUNREACH = 101,
    /// Network dropped connection because of reset
    ENETRESET = 102,
    /// Software caused connection abort
    ECONNABORTED = 103,
    /// Connection reset by peer
    ECONNRESET = 104,
    /// No buffer space available
    ENOBUFS = 105,
    /// Transport endpoint is already connected
    EISCONN = 106,
    /// Transport endpoint is not connected
    ENOTCONN = 107,
    /// Cannot send after transport endpoint shutdown
    ESHUTDOWN = 108,
    /// Too many references: cannot splice
    ETOOMANYREFS = 109,
    /// Connection timed out
    ETIMEDOUT = 110,
    /// Connection refused
    ECONNREFUSED = 111,
    /// Host is down
    EHOSTDOWN = 112,
    /// No route to host
    EHOSTUNREACH = 113,
    /// Operation already in progress
    EALREADY = 114,
    /// Operation now in progress
    EINPROGRESS = 115,
    /// Stale file handle
    ESTALE = 116,
    /// Structure needs cleaning
    EUCLEAN = 117,
    /// Not a XENIX named type file
    ENOTNAM = 118,
    /// No XENIX semaphores available
    ENAVAIL = 119,
    /// Is a named type file
    EISNAM = 120,
    /// Remote I/O error
    EREMOTEIO = 121,
    /// Quota exceeded
    EDQUOT = 122,
    /// No medium found
    ENOMEDIUM = 123,
    /// Wrong medium type
    EMEDIUMTYPE = 124,
    /// Operation Canceled
    ECANCELED = 125,
    /// Required key not available
    ENOKEY = 126,
    /// Key has expired
    EKEYEXPIRED = 127,
    /// Key has been revoked
    EKEYREVOKED = 128,
    /// Key was rejected by service
    EKEYREJECTED = 129,
    /// Owner died (for robust mutexes)
    EOWNERDEAD = 130,
    /// State not recoverable
    ENOTRECOVERABLE = 131,

    /// Operation not possible due to RF-kill
    ERFKILL = 132,

    /// Memory page has hardware error
    EHWPOISON = 133,

    /// Restart of an interrupted system call. For kernel internal use only.
    ERESTARTSYS = 512,

    /// Unconditional restart of an interrupted system call, even if the signal handler does not
    /// have `SA_RESTART`. For kernel internal use only.
    ERESTARTNOINTR = 513,
}

<<<<<<< HEAD
/// Error used in this crate.
///
/// This wraps an [`Errno`] and potentially provides additional information. The error number is returned to the
/// userspace from the syscall if the error reaches syscall invocation.
///
/// This type is convertible to and from various other error types.
#[ostd_error]
#[derive(Snafu, Debug, Clone)]
#[snafu(visibility(pub))]
#[snafu(display("{errno:?}{} ({context})", msg.map(|s| format!(": {s}")).unwrap_or_default()))]
||||||| 419483529
/// error used in this crate
#[derive(Clone, Copy, Debug)]
=======
/// An error with an error number and a source location.
///
/// The location identifies where this error was constructed,
/// including where an external error was converted into this type.
/// Propagating an existing error preserves its original location.
#[derive(Clone, Copy, Debug)]
>>>>>>> 2912c53908ad0e910fa7659f3b4ba1cc6b1a2d0e
pub struct Error {
    errno: Errno,
<<<<<<< HEAD
    msg: Option<&'static str>,
||||||| 419483529
    #[expect(dead_code)]
    msg: Option<&'static str>,
=======
    location: &'static Location<'static>,
>>>>>>> 2912c53908ad0e910fa7659f3b4ba1cc6b1a2d0e
}

/// The error number, message, and captured context.
#[cfg(not(baseline_asterinas))]
#[derive(Clone, Copy, serde::Serialize)]
pub struct ErrorDefaultProjection {
    errno: i32,
    msg: Option<&'static str>,
    context: StackInfoDefaultProjection,
}

#[cfg(not(baseline_asterinas))]
impl DefaultProjection for Error {
    type Projection = ErrorDefaultProjection;

    fn default_projection(&self) -> Self::Projection {
        ErrorDefaultProjection {
            errno: self.errno as i32,
            msg: self.msg,
            context: self.context.as_ref().default_projection(),
        }
    }
}

/// An error select which should never be returned, because it's return is not reachable. This
/// should be used in place of [`unreachable!`] when at all possible. For example, instead of
/// `v.unwrap()` use `v.context(UNREACHABLE_SNAFU)?`.
pub const UNREACHABLE_SNAFU: Snafu<Errno, Option<&'static str>> = Snafu {
    errno: Errno::ENOTRECOVERABLE,
    msg: Some("reached unreachable code"),
};

impl Error {
<<<<<<< HEAD
    // TODO(arthurp): These error constructors are deeply nested (this or new wrapped by one of the
    // `From::from` below). This will waste a bunch of stack frames that could have been used for
    // error context since they will contain frames from the error construction path. We may want to
    // provide a way to skip additional frames in some cases.

    #[track_caller]
    pub fn new(errno: Errno) -> Self {
        Snafu { errno, msg: None }.build()
    }

    #[track_caller]
    pub fn with_message(errno: Errno, msg: &'static str) -> Self {
        Snafu {
            errno,
            msg: Some(msg),
        }
        .build()
    }

    #[track_caller]
    pub fn from_ostd_error(errno: Errno, msg: &'static str, error: impl ostd::OstdError) -> Self {
        // TODO: Use `error.to_string()` instead of `msg` to avoid losing information, but this
        // requires support for String in Error.
||||||| 419483529
    pub const fn new(errno: Errno) -> Self {
        Error { errno, msg: None }
    }

    pub const fn with_message(errno: Errno, msg: &'static str) -> Self {
=======
    /// Creates an error with the given error number and the caller's source location.
    ///
    /// Use [`errno!`](crate::errno) when the error number is a known variant.
    /// Call this method directly when the error number is computed at runtime.
    #[track_caller]
    pub const fn new(errno: Errno) -> Self {
>>>>>>> 2912c53908ad0e910fa7659f3b4ba1cc6b1a2d0e
        Error {
            errno,
<<<<<<< HEAD
            msg: Some(msg),
            // Avoiding this clone would be nice, but not required. Fixing it would require a way to
            // move the stack info out of an OstdError.
            context: Box::new(
                error
                    .stack_info()
                    .cloned()
                    .unwrap_or_else(|| StackInfo::new(2)),
            ),
||||||| 419483529
            msg: Some(msg),
=======
            location: Location::caller(),
>>>>>>> 2912c53908ad0e910fa7659f3b4ba1cc6b1a2d0e
        }
    }

    /// Returns the location where this error was constructed.
    ///
    /// Propagating the error preserves this location.
    pub const fn location(&self) -> &'static Location<'static> {
        self.location
    }

    /// Returns the error number.
    pub const fn error(&self) -> Errno {
        self.errno
    }
}

<<<<<<< HEAD
#[cfg(not(baseline_asterinas))]
impl From<OQueueError> for Error {
    #[track_caller]
    fn from(value: OQueueError) -> Self {
        match value {
            OQueueError::Unsupported { .. } => {
                Self::from_ostd_error(Errno::ECONNREFUSED, "OQueue operation unsupported", value)
            }
            OQueueError::ResourceUnavailable { .. } => {
                Self::from_ostd_error(Errno::ECONNREFUSED, "OQueue resource not available", value)
            }
            OQueueError::Revoked { .. } => {
                Self::from_ostd_error(Errno::ECANCELED, "OQueue observer detached", value)
            }
            _ => UNREACHABLE_SNAFU.build(),
        }
    }
}

||||||| 419483529
=======
/// Constructs a kernel error at the call site from an `Errno` variant name.
///
/// The optional message documents the error in the source; it is neither
/// evaluated nor stored in the error.
#[macro_export]
macro_rules! errno {
    ($errno:ident $(, $message:expr)? $(,)?) => {
        $crate::error::Error::new($crate::error::Errno::$errno)
    };
}

>>>>>>> 2912c53908ad0e910fa7659f3b4ba1cc6b1a2d0e
impl From<Errno> for Error {
    #[track_caller]
    fn from(errno: Errno) -> Self {
        Error::new(errno)
    }
}

impl AsRef<Error> for Error {
    fn as_ref(&self) -> &Error {
        self
    }
}

impl From<ostd::Error> for Error {
<<<<<<< HEAD
    // TODO(arthurp): This should be replaced with a proper wrapping of ostd::Error as a source.
    #[track_caller]
||||||| 419483529
=======
    #[track_caller]
>>>>>>> 2912c53908ad0e910fa7659f3b4ba1cc6b1a2d0e
    fn from(ostd_error: ostd::Error) -> Self {
        match ostd_error {
<<<<<<< HEAD
            ostd::Error::AccessDenied { context } => Error {
                errno: Errno::EFAULT,
                msg: None,
                context,
            },
            ostd::Error::NoMemory { context } => Error {
                errno: Errno::ENOMEM,
                msg: None,
                context,
            },
            ostd::Error::InvalidArgs { context } => Error {
                errno: Errno::EINVAL,
                msg: None,
                context,
            },
            ostd::Error::IoError { context } => Error {
                errno: Errno::EIO,
                msg: None,
                context,
            },
            ostd::Error::NotEnoughResources { context } => Error {
                errno: Errno::EBUSY,
                msg: None,
                context,
            },
            ostd::Error::PageFault { context } => Error {
                errno: Errno::EFAULT,
                msg: None,
                context,
            },
            ostd::Error::Overflow { context } => Error {
                errno: Errno::EOVERFLOW,
                msg: None,
                context,
            },
            #[cfg(not(baseline_asterinas))]
            ostd::Error::OQueueError { source } => source.into(),
||||||| 419483529
            ostd::Error::AccessDenied => Error::new(Errno::EFAULT),
            ostd::Error::NoMemory => Error::new(Errno::ENOMEM),
            ostd::Error::InvalidArgs => Error::new(Errno::EINVAL),
            ostd::Error::IoError => Error::new(Errno::EIO),
            ostd::Error::NotEnoughResources => Error::new(Errno::EBUSY),
            ostd::Error::PageFault => Error::new(Errno::EFAULT),
            ostd::Error::Overflow => Error::new(Errno::EOVERFLOW),
=======
            ostd::Error::AccessDenied => errno!(EFAULT),
            ostd::Error::NoMemory => errno!(ENOMEM),
            ostd::Error::InvalidArgs => errno!(EINVAL),
            ostd::Error::IoError => errno!(EIO),
            ostd::Error::NotEnoughResources => errno!(EBUSY),
            ostd::Error::PageFault => errno!(EFAULT),
            ostd::Error::Overflow => errno!(EOVERFLOW),
>>>>>>> 2912c53908ad0e910fa7659f3b4ba1cc6b1a2d0e
        }
    }
}

impl From<(ostd::Error, usize)> for Error {
    // Used in fallible memory read/write API
    #[track_caller]
    fn from(ostd_error: (ostd::Error, usize)) -> Self {
        Error::from(ostd_error.0)
    }
}

impl From<(Error, usize)> for Error {
    // Used in fallible remote process memory read/write API.
    // No `#[track_caller]` is needed because this does not construct a new error.
    fn from(err: (Error, usize)) -> Self {
        err.0
    }
}

impl From<aster_block::bio::BioEnqueueError> for Error {
    #[track_caller]
    fn from(error: aster_block::bio::BioEnqueueError) -> Self {
        match error {
            aster_block::bio::BioEnqueueError::IsFull => {
                errno!(EBUSY, "The request queue is full")
            }
            aster_block::bio::BioEnqueueError::Refused => {
                errno!(EBUSY, "Refuse to enqueue the bio")
            }
            aster_block::bio::BioEnqueueError::TooBig => {
                errno!(EINVAL, "Bio is too big")
            }
            #[cfg(not(baseline_asterinas))]
            aster_block::bio::BioEnqueueError::OQueueError(err) => err.into(),
        }
    }
}

impl From<aster_block::bio::BioStatus> for Error {
    #[track_caller]
    fn from(err_status: aster_block::bio::BioStatus) -> Self {
        match err_status {
            aster_block::bio::BioStatus::NotSupported => {
                errno!(EOPNOTSUPP, "I/O operation is not supported")
            }
            aster_block::bio::BioStatus::NoSpace => {
                errno!(ENOSPC, "Insufficient space on device")
            }
            aster_block::bio::BioStatus::IoError => {
                errno!(EIO, "I/O operation fails")
            }
            status => panic!("Can not convert the status: {:?} to an error", status),
        }
    }
}

impl From<io_util::IoError> for Error {
    #[track_caller]
    fn from(error: io_util::IoError) -> Self {
        match error {
            io_util::IoError::Unsupported => {
                errno!(EOPNOTSUPP, "I/O operation is not supported")
            }
            io_util::IoError::OutOfSpace => {
                errno!(ENOSPC, "Insufficient space on device")
            }
            io_util::IoError::Failed => errno!(EIO, "I/O operation fails"),
        }
    }
}

impl From<core::num::TryFromIntError> for Error {
    #[track_caller]
    fn from(_: core::num::TryFromIntError) -> Self {
        errno!(EINVAL, "Invalid integer")
    }
}

impl From<core::str::Utf8Error> for Error {
    #[track_caller]
    fn from(_: core::str::Utf8Error) -> Self {
        errno!(EINVAL, "Invalid utf-8 string")
    }
}

impl From<alloc::string::FromUtf8Error> for Error {
    #[track_caller]
    fn from(_: alloc::string::FromUtf8Error) -> Self {
        errno!(EINVAL, "Invalid utf-8 string")
    }
}

impl From<core::ffi::FromBytesUntilNulError> for Error {
    #[track_caller]
    fn from(_: core::ffi::FromBytesUntilNulError) -> Self {
        errno!(E2BIG, "Cannot find null in cstring")
    }
}

impl From<core::ffi::FromBytesWithNulError> for Error {
    #[track_caller]
    fn from(_: core::ffi::FromBytesWithNulError) -> Self {
        errno!(E2BIG, "Cannot find null in cstring")
    }
}

impl From<cpio_decoder::error::Error> for Error {
    #[track_caller]
    fn from(cpio_error: cpio_decoder::error::Error) -> Self {
        match cpio_error {
            cpio_decoder::error::Error::MagicError => {
                errno!(EINVAL, "CPIO invalid magic number")
            }
            cpio_decoder::error::Error::Utf8Error => {
                errno!(EINVAL, "CPIO invalid utf-8 string")
            }
            cpio_decoder::error::Error::ParseIntError => {
                errno!(EINVAL, "CPIO parse int error")
            }
            cpio_decoder::error::Error::FileTypeError => {
                errno!(EINVAL, "CPIO invalid file type")
            }
            cpio_decoder::error::Error::FileNameError => {
                errno!(EINVAL, "CPIO invalid file name")
            }
            cpio_decoder::error::Error::BufferShortError => {
                errno!(EINVAL, "CPIO buffer is too short")
            }
            cpio_decoder::error::Error::IoError => {
                errno!(EIO, "CPIO buffer I/O error")
            }
        }
    }
}

impl From<Error> for ostd::Error {
    // TODO(arthurp): This kind of conversion is probably a bad idea. This is only used in the VMO
    // code currently, and should be removed and the VMO code should use it's own error type.
    #[track_caller]
    fn from(error: Error) -> Self {
        match error.errno {
            Errno::EACCES => ostd::Error::AccessDenied {
                context: error.context,
            },
            Errno::EIO => ostd::Error::IoError {
                context: error.context,
            },
            Errno::ENOMEM => ostd::Error::NoMemory {
                context: error.context,
            },
            Errno::EFAULT => ostd::Error::PageFault {
                context: error.context,
            },
            Errno::EINVAL => ostd::Error::InvalidArgs {
                context: error.context,
            },
            Errno::EBUSY => ostd::Error::NotEnoughResources {
                context: error.context,
            },
            _ => ostd::Error::InvalidArgs {
                context: error.context,
            },
        }
    }
}

impl From<alloc::ffi::NulError> for Error {
    #[track_caller]
    fn from(_: alloc::ffi::NulError) -> Self {
        errno!(E2BIG, "Cannot find null in cstring")
    }
}

impl From<int_to_c_enum::TryFromIntError> for Error {
    #[track_caller]
    fn from(_: int_to_c_enum::TryFromIntError) -> Self {
        errno!(EINVAL, "Invalid enum value")
    }
}

impl From<aster_device::common::Error> for Error {
    #[track_caller]
    fn from(err: aster_device::common::Error) -> Self {
        use aster_device::common::Error::*;
        match err {
            AlreadyAdded | AlreadyBound => errno!(EBUSY),
            NotAdded | NotBound | ParentNotAdded | DriverUnregistered | NoDevNum => {
                errno!(ENODEV)
            }
            HasChildren => errno!(ENOTEMPTY),
            NameConflict => errno!(EEXIST),
            NotFound | NoDriver => errno!(ENOENT),
            InvalidName | InvalidValue => errno!(EINVAL),
            ProbeFailed | Attribute | Format | Hook => errno!(EIO),
            ResourceUnavailable => errno!(ENOSPC),
            MemoryBudgetExhausted => errno!(ENOMEM),
            SysTree(inner) => inner.into(),
        }
    }
}

impl From<aster_systree::Error> for Error {
    #[track_caller]
    fn from(err: aster_systree::Error) -> Self {
        use aster_systree::Error::*;
        match err {
            NotFound => errno!(ENOENT),
            InvalidOperation | InvalidName => errno!(EINVAL),
            ResourceUnavailable => errno!(EBUSY),
            MemoryBudgetExhausted => errno!(ENOMEM),
            AttributeError => errno!(EIO),
            PermissionDenied => errno!(EACCES),
            InternalError(_msg) => errno!(EIO, _msg),
            AlreadyExists => errno!(EEXIST),
            Overflow => errno!(EOVERFLOW),
            PageFault => errno!(EFAULT),
            IsDead => errno!(ENODEV),
        }
    }
}

impl From<aster_util::printer::VmPrinterError> for Error {
    #[track_caller]
    fn from(value: aster_util::printer::VmPrinterError) -> Self {
        match value {
            aster_util::printer::VmPrinterError::PageFault => {
                errno!(EFAULT, "Page fault occurred during VmPrinter write")
            }
        }
    }
}

#[cfg(ktest)]
mod tests {
    use ostd::prelude::*;

    use super::*;

    #[ktest]
    fn construction_location() {
        let line = line!() + 1;
        let error = Error::new(Errno::EINVAL);
        assert_eq!(error.location().file(), file!());
        assert_eq!(error.location().line(), line);

        let line = line!() + 1;
        let error = errno!(EINVAL, "invalid argument");
        assert_eq!(error.error(), Errno::EINVAL);
        assert_eq!(error.location().line(), line);

        let line = line!() + 1;
        const ERROR: Error = errno!(EINVAL,);
        assert_eq!(ERROR.error(), Errno::EINVAL);
        assert_eq!(ERROR.location().line(), line);

        let line = line!() + 2;
        fn fail() -> Result<(), Error> {
            Err(errno!(EINVAL))
        }
        assert_eq!(fail().unwrap_err().location().line(), line);

        let line = line!() + 2;
        fn fail_with_message() -> Result<(), Error> {
            Err(errno!(EINVAL, "invalid argument"))
        }
        assert_eq!(fail_with_message().unwrap_err().location().line(), line);
    }

    #[ktest]
    fn messages_are_not_evaluated() {
        const ERROR: Error = errno!(EINVAL, panic!("message must not be evaluated"),);
        assert_eq!(ERROR.error(), Errno::EINVAL);

        fn fail() -> Result<(), Error> {
            Err(errno!(EIO, panic!("message must not be evaluated"),))
        }
        assert_eq!(fail().unwrap_err().error(), Errno::EIO);
    }

    #[ktest]
    fn conversion_location() {
        let line = line!() + 1;
        let error = Error::from(Errno::EINVAL);
        assert_eq!(error.location().line(), line);

        let line = line!() + 1;
        let error: Error = ostd::Error::InvalidArgs.into();
        assert_eq!(error.location().line(), line);

        let line = line!() + 1;
        let error = Error::from((ostd::Error::PageFault, 0));
        assert_eq!(error.location().line(), line);

        let line = line!() + 2;
        fn convert() -> Result<(), Error> {
            Err(ostd::Error::InvalidArgs)?;
            Ok(())
        }
        let error = convert().unwrap_err();
        assert_eq!(error.location().file(), file!());
        assert_eq!(error.location().line(), line);
    }

    #[ktest]
    fn propagation_preserves_location() {
        fn propagate(error: Error) -> Result<(), Error> {
            Err(error)?;
            Ok(())
        }

        let original = errno!(EINVAL);
        let propagated = propagate(original).unwrap_err();
        assert_eq!(propagated.location(), original.location());

        let unpacked = Error::from((original, 0));
        assert_eq!(unpacked.location(), original.location());
    }
}
