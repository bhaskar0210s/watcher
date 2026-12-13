use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::ffi::c_char;
use core::ptr;

use crate::sys::os::*;
use crate::ui::format::push_int;

#[derive(Clone)]
pub struct ProcessUsage {
    pub pid: i32,
    pub name: String,
    pub value: f64, // CPU percent, or bytes of physical footprint
}

/// Runs a tool at utility QoS with a fixed environment and returns its
/// stdout, NUL-terminated so that strtol/strtod can't run past the end.
fn run(argv: &[*const c_char]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut fds = [0i32; 2];
    unsafe {
        if pipe(fds.as_mut_ptr()) != 0 {
            out.push(0);
            return out;
        }
        let mut actions: *mut core::ffi::c_void = ptr::null_mut();
        posix_spawn_file_actions_init(&mut actions);
        posix_spawn_file_actions_addopen(&mut actions, 0, c"/dev/null".as_ptr(), O_RDONLY, 0);
        posix_spawn_file_actions_adddup2(&mut actions, fds[1], 1);
        posix_spawn_file_actions_addopen(&mut actions, 2, c"/dev/null".as_ptr(), O_WRONLY, 0);

        let mut attributes: *mut core::ffi::c_void = ptr::null_mut();
        posix_spawnattr_init(&mut attributes);
        posix_spawnattr_setflags(&mut attributes, POSIX_SPAWN_CLOEXEC_DEFAULT);
        posix_spawnattr_set_qos_class_np(&mut attributes, QOS_CLASS_UTILITY);

        // The C locale keeps numbers like "12.5" parseable.
        let env = [c"LC_ALL=C".as_ptr(), c"PATH=/usr/bin:/bin".as_ptr(), ptr::null()];
        let mut pid = 0i32;
        let rc = posix_spawn(&mut pid, argv[0], &actions, &attributes, argv.as_ptr(), env.as_ptr());
        posix_spawn_file_actions_destroy(&mut actions);
        posix_spawnattr_destroy(&mut attributes);
        close(fds[1]);

        if rc == 0 {
            let mut buffer = vec![0u8; 16384];
            loop {
                let n = read(fds[0], buffer.as_mut_ptr().cast(), buffer.len());
                if n > 0 {
                    out.extend_from_slice(&buffer[..n as usize]);
                } else if n == 0 || errno() != EINTR {
                    break;
                }
            }
            let mut status = 0i32;
            while waitpid(pid, &mut status, 0) < 0 && errno() == EINTR {}
        }
        close(fds[0]);
    }
    out.push(0);
    out
}

fn is_blank(b: u8) -> bool {
    b == b' ' || b == b'\t'
}

/// The text from `start` to the end of the line, without surrounding blanks.
fn rest_of_line(line: &[u8], start: usize) -> String {
    let mut a = start.min(line.len());
    let mut b = line.len();
    while a < b && is_blank(line[a]) {
        a += 1;
    }
    while b > a && (is_blank(line[b - 1]) || line[b - 1] == b'\r') {
        b -= 1;
    }
    String::from_utf8_lossy(&line[a..b]).into_owned()
}

/// Splits NUL-terminated output into lines, giving each line's start offset.
fn lines(text: &[u8]) -> impl Iterator<Item = (usize, &[u8])> {
    let body = &text[..text.len().saturating_sub(1)];
    let mut offset = 0;
    body.split(|&b| b == b'\n').map(move |line| {
        let start = offset;
        offset += line.len() + 1;
        (start, line)
    })
}

/// strtol at `at`; returns the value and the offset just after it, or None
/// if no digits were found.
fn parse_long(text: &[u8], at: usize) -> Option<(i64, usize)> {
    let start = unsafe { text.as_ptr().add(at) }.cast::<c_char>();
    let mut end: *mut c_char = ptr::null_mut();
    let value = unsafe { strtol(start, &mut end, 10) };
    let used = end as usize - start as usize;
    (used > 0).then_some((value, at + used))
}

/// strtod at `at`, like `parse_long`.
fn parse_double(text: &[u8], at: usize) -> Option<(f64, usize)> {
    let start = unsafe { text.as_ptr().add(at) }.cast::<c_char>();
    let mut end: *mut c_char = ptr::null_mut();
    let value = unsafe { strtod(start, &mut end) };
    let used = end as usize - start as usize;
    (used > 0).then_some((value, at + used))
}

/// top prints sizes like "1760K", "775M+", "2.1G".
fn parse_size(token: &[u8]) -> f64 {
    let mut text = Vec::with_capacity(token.len() + 1);
    text.extend_from_slice(token);
    text.push(0);
    let (value, end) = parse_double(&text, 0).unwrap_or((0.0, 0));
    match text[end] {
        b'K' => value * 1024.0,
        b'M' => value * 1024.0 * 1024.0,
        b'G' => value * 1024.0 * 1024.0 * 1024.0,
        b'T' => value * 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => value,
    }
}

fn still_running(pid: i32) -> bool {
    (unsafe { kill(pid, 0) } == 0) || errno() == EPERM
}

fn sort_descending(rows: &mut [ProcessUsage]) {
    rows.sort_unstable_by(|a, b| b.value.total_cmp(&a.value));
}

/// Parses `ps -Aceo pid,pcpu,comm -r` output: the first `count` rows.
fn parse_ps(out: &[u8], count: usize) -> Vec<ProcessUsage> {
    let mut rows = Vec::new();
    for (start, line) in lines(out).skip(1) {
        if rows.len() >= count || line.iter().all(|&b| is_blank(b)) {
            continue; // (strtol would skip a blank line and read the next one)
        }
        let Some((pid, after_pid)) = parse_long(out, start) else { continue };
        let Some((cpu, after_cpu)) = parse_double(out, after_pid) else { continue };
        rows.push(ProcessUsage { pid: pid as i32, name: rest_of_line(line, after_cpu - start), value: cpu });
    }
    rows
}

/// Top CPU consumers as reported by /bin/ps, which is setuid and so sees
/// every user's processes. ~20 ms per call.
pub fn top_cpu_processes(count: usize) -> Vec<ProcessUsage> {
    let argv = [c"/bin/ps".as_ptr(), c"-Aceo".as_ptr(), c"pid,pcpu,comm".as_ptr(), c"-r".as_ptr(), ptr::null()];
    parse_ps(&run(&argv), count)
}

/// Parses `top -l 1 -o mem -stats pid,mem,command` output, keeping the rows
/// for which `keep(pid)` is true.
fn parse_top(out: &[u8], keep: impl Fn(i32) -> bool) -> Vec<ProcessUsage> {
    let mut rows = Vec::new();
    let mut in_table = false;
    for (start, line) in lines(out) {
        let mut p = 0;
        while p < line.len() && is_blank(line[p]) {
            p += 1;
        }
        if !in_table {
            in_table = line[p..].starts_with(b"PID");
            continue;
        }
        if p == line.len() {
            continue;
        }
        let Some((pid, after_pid)) = parse_long(out, start + p) else { continue };
        if pid < 0 {
            continue;
        }
        let mut size_start = (after_pid - start).min(line.len());
        while size_start < line.len() && is_blank(line[size_start]) {
            size_start += 1;
        }
        let mut size_end = size_start;
        while size_end < line.len() && line[size_end] != b' ' {
            size_end += 1;
        }
        if !keep(pid as i32) {
            continue;
        }
        rows.push(ProcessUsage {
            pid: pid as i32,
            name: rest_of_line(line, size_end),
            value: parse_size(&line[size_start..size_end]),
        });
    }
    rows
}

/// Physical footprint of the biggest processes owned by *other* users
/// (WindowServer and friends), which an unprivileged app can't inspect.
/// Runs /usr/bin/top: ~0.4 s of CPU, so callers cache the result.
pub fn foreign_memory_snapshot(count: usize) -> Vec<ProcessUsage> {
    let mut limit = String::new();
    push_int(&mut limit, count as i64);
    limit.push('\0');
    let argv = [
        c"/usr/bin/top".as_ptr(),
        c"-l".as_ptr(),
        c"1".as_ptr(),
        c"-o".as_ptr(),
        c"mem".as_ptr(),
        c"-n".as_ptr(),
        limit.as_ptr().cast(),
        c"-stats".as_ptr(),
        c"pid,mem,command".as_ptr(),
        ptr::null(),
    ];
    // Our own processes are read live; keep only the ones we can't inspect.
    parse_top(&run(&argv), |pid| footprint(pid).is_none())
}

/// Top memory consumers: our own processes read live via libproc (cheap and
/// exact), merged with a possibly stale foreign snapshot.
pub fn top_memory_processes(count: usize, foreign: &[ProcessUsage]) -> Vec<ProcessUsage> {
    let n = unsafe { proc_listallpids(ptr::null_mut(), 0) };
    if n <= 0 {
        return Vec::new();
    }
    let mut pids = vec![0i32; n as usize + 64];
    let n = unsafe { proc_listallpids(pids.as_mut_ptr().cast(), (pids.len() * 4) as i32) };
    if n <= 0 {
        return Vec::new();
    }
    pids.truncate(n as usize);

    let mut rows = Vec::with_capacity(pids.len());
    for &pid in &pids {
        if pid > 0 {
            if let Some(bytes) = footprint(pid) {
                rows.push(ProcessUsage { pid, name: String::new(), value: bytes as f64 });
            }
        }
    }
    for row in foreign {
        if still_running(row.pid) {
            rows.push(row.clone());
        }
    }
    sort_descending(&mut rows);
    rows.truncate(count);

    for row in rows.iter_mut().filter(|row| row.name.is_empty()) {
        let mut name = [0u8; 2 * MAXCOMLEN + 1];
        if unsafe { proc_name(row.pid, name.as_mut_ptr().cast(), name.len() as u32) } > 0 {
            row.name = c_string(&name);
        } else {
            let mut path = vec![0u8; PROC_PIDPATHINFO_MAXSIZE];
            if unsafe { proc_pidpath(row.pid, path.as_mut_ptr().cast(), path.len() as u32) } > 0 {
                let full = c_string(&path);
                row.name = String::from(full.rsplit('/').next().unwrap_or(&full));
            }
        }
    }
    rows
}

/// The NUL-terminated text at the start of `buffer`.
fn c_string(buffer: &[u8]) -> String {
    let len = buffer.iter().position(|&b| b == 0).unwrap_or(buffer.len());
    String::from_utf8_lossy(&buffer[..len]).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Vec<u8> {
        let mut v = s.as_bytes().to_vec();
        v.push(0);
        v
    }

    #[test]
    fn parses_ps() {
        let out = text("  PID  %CPU COMM\n  412  12.5 WindowServer\n 9001   3.0 Google Chrome Helper (Renderer)  \n   77   0.0 x\n");
        let rows = parse_ps(&out, 2);
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].pid, rows[0].value, rows[0].name.as_str()), (412, 12.5, "WindowServer"));
        assert_eq!((rows[1].pid, rows[1].name.as_str()), (9001, "Google Chrome Helper (Renderer)"));
    }

    #[test]
    fn parses_top() {
        let out = text(
            "Processes: 700 total\nLoad Avg: 1.0\n\nPID    MEM    COMMAND\n412    1760K  WindowServer\n88     775M+  kernel_task\n3      2.1G   launchd\n-1     5M     bad\n",
        );
        let rows = parse_top(&out, |pid| pid != 3);
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].pid, rows[0].value, rows[0].name.as_str()), (412, 1760.0 * 1024.0, "WindowServer"));
        assert_eq!((rows[1].pid, rows[1].value, rows[1].name.as_str()), (88, 775.0 * 1048576.0, "kernel_task"));
    }

    #[test]
    fn parses_sizes() {
        assert_eq!(parse_size(b"2.1G"), 2.1 * 1073741824.0);
        assert_eq!(parse_size(b"512"), 512.0);
        assert_eq!(parse_size(b""), 0.0);
    }
}
