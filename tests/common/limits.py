import resource
import subprocess
import sys


def cap(kind, maximum):
    soft, hard = resource.getrlimit(kind)
    limit = min([maximum] + [n for n in (soft, hard) if n != resource.RLIM_INFINITY])
    if limit != soft:
        resource.setrlimit(kind, (limit, limit))


cap(resource.RLIMIT_CORE, 0)
cap(resource.RLIMIT_CPU, 6)
cap(resource.RLIMIT_NOFILE, 64)
cap(resource.RLIMIT_FSIZE, 8 * 1024 * 1024)
if sys.platform == "linux":
    cap(resource.RLIMIT_AS, 512 * 1024 * 1024)
    cap(resource.RLIMIT_STACK, 8 * 1024 * 1024)
elif sys.platform == "darwin":
    stack, _ = resource.getrlimit(resource.RLIMIT_STACK)
    if stack == resource.RLIM_INFINITY or stack > 8 * 1024 * 1024:
        raise RuntimeError("expected bounded macOS stack")

result = subprocess.run(sys.argv[1:], timeout=10)
peak = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
if sys.platform == "darwin" and peak > 256 * 1024 * 1024:
    raise RuntimeError("fuzzing child exceeded 256 MiB peak RSS")
sys.exit(result.returncode)
