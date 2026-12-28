# One line per network: visits a second, memory, and the raw answer for one position (to compare backends).
import json, os, subprocess, sys, tempfile, time
exe, threads, nets = sys.argv[1], int(sys.argv[2]), sys.argv[3:]
extra = os.environ.get("KATA_EXTRA", "")
M = [["B","Q16"],["W","D4"],["B","Q4"],["W","D16"],["B","F3"],["W","C6"]]
for net in nets:
    d = tempfile.mkdtemp(); cfg = d + "/a.cfg"
    open(cfg, "w").write(f"logDir={d}/l\nnumAnalysisThreads=1\nnumSearchThreadsPerAnalysisThread={threads}\nnnMaxBatchSize={threads}\nnnCacheSizePowerOfTwo=14\nnnMutexPoolSizePowerOfTwo=12\nmaxVisits=20\nnnRandomize=false\n" + extra + "\n")
    err = open(d + "/err", "w")
    p = subprocess.Popen([exe, "analysis", "-config", cfg, "-model", net], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=err, text=True)
    def ask(v, moves, size=19):
        p.stdin.write(json.dumps({"id": "x", "initialPlayer": "B", "moves": moves, "rules": "japanese", "komi": 6.5, "boardXSize": size, "boardYSize": size, "maxVisits": v}) + "\n"); p.stdin.flush()
        return json.loads(p.stdout.readline())
    try:
        t = time.time(); ask(1, []); load = time.time() - t
        one = ask(1, M)["rootInfo"]
        t = time.time(); ask(20, M[:4]); per = (time.time() - t) / 20
        n = max(20, min(1500, int(6 / per)))
        def rate(moves, size):
            t = time.time(); r = ask(n, moves, size); return r["rootInfo"]["visits"] / (time.time() - t)
        s19, s9 = rate(M[:5], 19), rate([["B","E5"],["W","E3"]], 9)
        mem = ""
        if os.path.exists(f"/proc/{p.pid}/status"):
            mem = [l.split()[1] for l in open(f"/proc/{p.pid}/status") if l.startswith("VmHWM")][0]
        else:
            mem = subprocess.run(["ps", "-o", "rss=", "-p", str(p.pid)], capture_output=True, text=True).stdout.strip()
        print(f"RESULT {os.path.basename(net)[:32]:32} t={threads} start {load:5.1f}s 19x19 {s19:7.1f} v/s 9x9 {s9:7.1f} v/s {int(mem)//1024:5} MB  raw score {one['scoreLead']:.3f} win {one['winrate']:.4f}", flush=True)
        p.stdin.close(); p.wait(30)
    except Exception as e:
        p.kill(); print("RESULT", os.path.basename(net), "FAILED", repr(e), open(d + "/err").read()[-600:].replace("\n", " | "), flush=True)
