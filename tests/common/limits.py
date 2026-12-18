import os
import signal
import subprocess
import sys
import time

if os.name == "posix":
    import resource


CPU_SECONDS = 6


def cap(kind, maximum):
    soft, hard = resource.getrlimit(kind)
    limit = min([maximum] + [n for n in (soft, hard) if n != resource.RLIM_INFINITY])
    if limit != soft:
        resource.setrlimit(kind, (limit, limit))


def apply_limits():
    cap(resource.RLIMIT_CORE, 0)
    cap(resource.RLIMIT_CPU, CPU_SECONDS)
    cap(resource.RLIMIT_NOFILE, 64)
    cap(resource.RLIMIT_FSIZE, 8 * 1024 * 1024)
    if sys.platform == "linux":
        cap(resource.RLIMIT_AS, 512 * 1024 * 1024)
        cap(resource.RLIMIT_STACK, 8 * 1024 * 1024)
    elif sys.platform == "darwin":
        stack, _ = resource.getrlimit(resource.RLIMIT_STACK)
        if stack == resource.RLIM_INFINITY or stack > 8 * 1024 * 1024:
            raise RuntimeError("expected bounded macOS stack")


def main():
    if os.name == "posix":
        apply_limits()
    started = time.monotonic()
    try:
        code = subprocess.run(sys.argv[1:]).returncode
        reason = f"exit {code}"
        if code < 0:
            reason = f"signal {-code}"
            code = 128 - code
    except OSError as error:
        code, reason = 125, f"launch failed: {error}"

    elapsed = time.monotonic() - started
    cpu = "unavailable"
    if os.name == "posix":
        usage = resource.getrusage(resource.RUSAGE_CHILDREN)
        seconds = usage.ru_utime + usage.ru_stime
        cpu = f"{seconds:.3f}s"
        if seconds > CPU_SECONDS or code == 128 + signal.SIGXCPU:
            code, reason = 125, f"CPU limit ({CPU_SECONDS}s), {reason}"
        elif sys.platform == "darwin" and usage.ru_maxrss > 256 * 1024 * 1024:
            code, reason = 125, "peak RSS exceeded 256 MiB"
    print(f"\nworker: {reason}, cpu={cpu}, elapsed={elapsed:.3f}s", file=sys.stderr)
    return code


sys.exit(main())
