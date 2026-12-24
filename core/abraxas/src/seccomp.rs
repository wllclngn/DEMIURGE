//! seccomp-bpf syscall whitelist for ABRAXAS daemon.
//!
//! Restricts the process to the syscalls its event loop makes once the
//! filter is on: The set montauk's --trace-syscall-set measured over the
//! daemon's paths in its tests, and the one a path those runs did not take
//! needs, named beside its number. clock_gettime is not among them: The
//! daemon has the time of time(), which the vDSO answers whatever clock the
//! kernel is on. Nor is uretprobe, which montauk's own probes make and the
//! kernel passes through every filter. Uses raw BPF instructions +
//! prctl(PR_SET_SECCOMP). No libseccomp.
//!
//! SECCOMP_RET_KILL_PROCESS on any syscall not in the whitelist.

// BPF instruction encoding
const BPF_LD: u16 = 0x00;
const BPF_JMP: u16 = 0x05;
const BPF_RET: u16 = 0x06;
const BPF_W: u16 = 0x00;
const BPF_ABS: u16 = 0x20;
const BPF_JEQ: u16 = 0x10;
const BPF_K: u16 = 0x00;

// seccomp constants
const SECCOMP_RET_KILL_PROCESS: u32 = 0x80000000;
const SECCOMP_RET_ALLOW: u32 = 0x7fff0000;
const SECCOMP_MODE_FILTER: libc::c_int = 2;

// Architecture
const AUDIT_ARCH_X86_64: u32 = 0xc000003e;

// seccomp_data offsets
const OFFSET_ARCH: u32 = 4;
const OFFSET_NR: u32 = 0;

#[repr(C)]
struct SockFilter {
    code: u16,
    jt: u8,
    jf: u8,
    k: u32,
}

#[repr(C)]
struct SockFprog {
    len: u16,
    filter: *const SockFilter,
}

const fn bpf_stmt(code: u16, k: u32) -> SockFilter {
    SockFilter { code, jt: 0, jf: 0, k }
}

const fn bpf_jump(code: u16, k: u32, jt: u8, jf: u8) -> SockFilter {
    SockFilter { code, jt, jf, k }
}

/// x86_64 numbers (asm/unistd_64.h).
pub const ALLOWED: &[u32] = &[
    0,   // read
    1,   // write
    3,   // close
    5,   // fstat
    8,   // lseek
    9,   // mmap
    11,  // munmap
    12,  // brk: malloc growing the heap past what the runs allocated
    44,  // sendto
    46,  // sendmsg
    47,  // recvmsg
    72,  // fcntl
    77,  // ftruncate
    87,  // unlink
    202, // futex
    231, // exit_group
    257, // openat
    262, // newfstatat
    271, // ppoll
    319, // memfd_create
    332, // statx
    425, // io_uring_setup
    426, // io_uring_enter
];

fn program() -> Vec<SockFilter> {
    let mut f = vec![
        // Load architecture
        bpf_stmt(BPF_LD | BPF_W | BPF_ABS, OFFSET_ARCH),
        // Verify x86_64 -- kill if wrong arch
        bpf_jump(BPF_JMP | BPF_JEQ | BPF_K, AUDIT_ARCH_X86_64, 1, 0),
        bpf_stmt(BPF_RET | BPF_K, SECCOMP_RET_KILL_PROCESS),
        // Load syscall number
        bpf_stmt(BPF_LD | BPF_W | BPF_ABS, OFFSET_NR),
    ];
    for &nr in ALLOWED {
        f.push(bpf_jump(BPF_JMP | BPF_JEQ | BPF_K, nr, 0, 1));
        f.push(bpf_stmt(BPF_RET | BPF_K, SECCOMP_RET_ALLOW));
    }
    f.push(bpf_stmt(BPF_RET | BPF_K, SECCOMP_RET_KILL_PROCESS));
    f
}

pub fn install_filter() -> bool {
    let filter = program();
    let prog = SockFprog {
        len: filter.len() as u16,
        filter: filter.as_ptr(),
    };

    unsafe {
        libc::prctl(
            libc::PR_SET_SECCOMP,
            SECCOMP_MODE_FILTER,
            &prog as *const SockFprog,
        ) == 0
    }
}
