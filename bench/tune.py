# Times the engine the way the app asks it: tune.py ENGINE QUICK STRONG HUMAN
# Every line is one fresh engine with the settings of host.rs, on the same positions. The rounds go
# through all settings in turn, so that a slow minute of the runner does not hit one of them alone.
import json, os, queue, statistics as st, subprocess, sys, tempfile, threading, time
exe, quick, strong, human = sys.argv[1:5]
GAMES = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "moves.json")))
# Far enough apart that no search helps the next one through the cache.
SPOTS = [g[:n] for n in range(10, 186, 30) for g in GAMES]
WARM = [GAMES[0][:n] for n in (3, 5, 7)]
ROUNDS = int(os.environ.get("ROUNDS", 3))

class Engine:
    def __init__(self, model, searches, threads, batch, servers, people):
        d = tempfile.mkdtemp()
        s = {"reportAnalysisWinratesAs": "BLACK", "logToStderr": "true", "numAnalysisThreads": searches, "numSearchThreadsPerAnalysisThread": threads,
             "nnMaxBatchSize": batch, "nnCacheSizePowerOfTwo": 17, "nnMutexPoolSizePowerOfTwo": 13, "maxVisits": 40, "homeDataDir": f'"{d}"'}
        if servers > 1: s["numNNServerThreadsPerModel"] = servers
        open(d + "/a.cfg", "w").write("".join(f"{k} = {v}\n" for k, v in s.items()))
        self.err = d + "/err"
        self.p = subprocess.Popen([exe, "analysis", "-quit-without-waiting", "-model", model, *(["-human-model", human] if people else []), "-config", d + "/a.cfg"],
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=open(self.err, "w"), text=True)
        self.people, self.next, self.got = people, 0, queue.Queue()
        threading.Thread(target=self.read, daemon=True).start()
    def read(self):
        for line in self.p.stdout:
            r = json.loads(line)
            if "error" in r or "warning" in r: print("SAYS", line.strip()[:300], flush=True)
            if not r.get("isDuringSearch"): self.got.put((time.time(), r))
        self.got.put(None)
    def ask(self, moves, visits):
        self.next += 1
        q = {"id": str(self.next), "initialPlayer": "B", "moves": moves, "rules": "japanese", "komi": 6.5, "boardXSize": 19, "boardYSize": 19,
             "maxVisits": visits, "includeOwnership": not self.people, "reportDuringSearchEvery": 0.5}
        if self.people: q |= {"includePolicy": True, "overrideSettings": {"humanSLProfile": "rank_8k", "ignorePreRootHistory": False, "rootNumSymmetriesToSample": 2}}
        self.p.stdin.write(json.dumps(q) + "\n"); self.p.stdin.flush()
        return str(self.next), time.time()
    def run(self, spots, visits, beside):
        """The seconds for each answer and for all, with so many questions open at a time."""
        waits, open_, spots, start = [], {}, list(spots), time.time()
        while spots or open_:
            while spots and len(open_) < beside:
                i, t = self.ask(spots.pop(0), visits); open_[i] = t
            got = self.got.get(timeout=240)
            if got is None: raise RuntimeError(open(self.err).read()[-500:])
            waits.append(got[0] - open_.pop(got[1]["id"]))
        return waits, time.time() - start
    def end(self):
        self.p.stdin.close(); self.p.wait(20)

# name, network, people?, visits, asked at a time, the settings (searches, threads, batch, servers) with today's first
JOBS = [
    ("check 40, one", strong, False, 40, 1, [(4, 4, 16, 1), (4, 1, 16, 1), (4, 2, 16, 1), (4, 3, 16, 1), (4, 5, 16, 1), (4, 4, 16, 2), (4, 2, 16, 2)]),
    ("check 160, one", strong, False, 160, 1, [(4, 4, 16, 1), (4, 1, 16, 1), (4, 2, 16, 1), (4, 8, 16, 1)]),
    ("first 4, two", strong, False, 4, 2, [(4, 4, 16, 1), (4, 1, 16, 1), (4, 1, 16, 2)]),
    ("first 4, seven", strong, False, 4, 7, [(4, 4, 16, 1), (8, 4, 16, 1), (2, 4, 16, 1), (1, 4, 16, 1), (4, 4, 16, 2)]),
    ("opponent 60", quick, True, 60, 1, [(1, 4, 4, 1), (1, 1, 4, 1), (1, 2, 4, 1), (1, 8, 8, 1)]),
    ("opponent 16", quick, True, 16, 1, [(1, 4, 4, 1), (1, 1, 4, 1), (1, 2, 4, 1)]),
]
found = {}
for turn in range(ROUNDS):
    for name, net, people, visits, beside, shapes in JOBS:
        for shape in shapes if turn % 2 == 0 else shapes[::-1]:
            try:
                e = Engine(net, *shape, people)
                e.run(WARM, visits, beside)
                spots = SPOTS[:16] if visits == 160 else SPOTS
                waits, total = e.run(spots, visits, beside)
                e.end()
                found.setdefault((name, shape), []).append((total / len(spots), st.median(waits)))
                print(f"RUN {turn} {name:15} {shape} each {total/len(spots):.3f} s, middle wait {st.median(waits):.3f} s", flush=True)
            except Exception as x: print("RUN", turn, name, shape, "FAILED", repr(x)[:600], flush=True)
print()
for name, *_, shapes in JOBS:
    base = st.median(a for a, _ in found[name, shapes[0]])
    for s in shapes:
        if (name, s) not in found: continue
        each = [a for a, _ in found[name, s]]
        print(f"RESULT {name:15} searches {s[0]} threads {s[1]} batch {s[2]:2} servers {s[3]}  {st.median(each):.3f} s a position ({min(each):.3f} to {max(each):.3f}), {base / st.median(each):.2f} times today, middle wait {st.median(w for _, w in found[name, s]):.3f} s")
