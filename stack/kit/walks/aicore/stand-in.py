#!/usr/bin/env python3
# Stands in for `aicore` until the core's program comes: protocol 1 over $AICORE_FOLDER/socket. A turn is one
# request to the model at ANTHROPIC_BASE_URL of the agent's `env`, made by a process of its own that outlives
# this one, as a console does. A terminal is what was typed into it, printed back. No model, no client: enough
# for the walks to count requests, see states and look at a console.
import json, os, re, signal, socketserver, subprocess, sys, threading, time, urllib.request
from http.server import BaseHTTPRequestHandler
from urllib.parse import parse_qs, urlsplit

folder = os.environ.get("AICORE_FOLDER", "")


def read(path, default=None):
    try:
        with open(path) as f:
            return json.load(f)
    except FileNotFoundError:
        return default


def write(path, value):
    with open(path + ".new", "w") as f:
        json.dump(value, f)
    os.replace(path + ".new", path)


def ask(job):
    """The console: asks the model once and leaves the answer in a file."""
    said = read(job)
    body = {"model": said["model"], "system": said["system"], "messages": said["messages"],
            "max_tokens": 1000, "tools": [{"name": "read", "input_schema": {"type": "object"}}]}
    began = time.time()
    try:
        request = urllib.request.Request(said["url"] + "/v1/messages", json.dumps(body).encode(),
                                         {"content-type": "application/json"})
        with urllib.request.urlopen(request, timeout=3600) as answer:
            got = json.load(answer)
        usage = got.get("usage", {})
        result = {"text": "".join(b.get("text", "") for b in got["content"]),
                  "usage": {"requests": 1, "input": usage.get("input_tokens", 0), "cached": 0,
                            "output": usage.get("output_tokens", 0), "model": got.get("model"),
                            "ms": int((time.time() - began) * 1000)}}
    except urllib.error.HTTPError as e:
        result = {"code": {401: "sign_in", 429: "limit"}.get(e.code, "model")}
    except Exception:
        result = {"code": "model"}
    # A `MAKE-<word>` in the letter is the work of the turn: a file `<word>` committed in its folder.
    for word in re.findall(r"MAKE-([A-Z]+)", said["messages"][-1]["content"]):
        open(os.path.join(said["work"], word), "w").close()
        git = ["git", "-C", said["work"], "-c", "user.name=s", "-c", "user.email=s@stand"]
        subprocess.run(git + ["add", word], check=False)
        subprocess.run(git + ["commit", "-qm", "work " + word], check=False)
    write(job + ".answer", result)


class State:
    def __init__(self):
        self.path = os.path.join(folder, "state.json")
        self.kept = read(self.path, {"n": 0, "agents": {}, "floors": {}, "talks": {}, "turns": {}})
        self.changed = threading.Condition()
        self.children = {}
        # Consoles by (agent, talk): the pieces each has printed. Views of them by id.
        self.consoles, self.views = {}, {}

    def job(self, id):
        return os.path.join(folder, "turn-" + id.replace(":", "_"))

    def save(self):
        write(self.path, self.kept)

    def tell(self, turn, state, **more):
        self.kept["n"] += 1
        turn.update(state=state, n=self.kept["n"], **more)
        self.save()
        self.changed.notify_all()

    def alive(self, turn):
        """Whether the console of an asked turn still works, over a start of this program too."""
        child = self.children.get(turn["id"])
        if child:
            return child.poll() is None
        try:
            with open("/proc/%d/cmdline" % turn["pid"], "rb") as f:
                return self.job(turn["id"]).encode() in f.read()
        except FileNotFoundError:
            if os.path.isdir("/proc"):
                return False
        try:  # No /proc: a stand on the desk.
            os.kill(turn["pid"], 0)
            return True
        except ProcessLookupError:
            return False

    def under_floors(self, turn):
        floors = self.kept["floors"].get(turn["agent"], {})
        return any(turn["rests"].get(k, 0) < floors.get(k, 0) for k in ("life", "generation"))

    def talk(self, turn):
        """The talk the turn goes on; what rests on less than the turn does begins anew."""
        key = turn["agent"] + " " + turn["talk"]
        rests = {k: turn["rests"].get(k, 0) for k in ("life", "generation")}
        talk = self.kept["talks"].get(key)
        if not talk or talk["rests"] != rests:
            talk = self.kept["talks"][key] = {"rests": rests, "messages": []}
        return talk

    def start(self, turn, note=None):
        agent = self.kept["agents"][turn["agent"]]
        talk = self.talk(turn)
        words = turn["message"] if talk["messages"] else "\n\n".join(filter(None, [turn.get("opening"), turn["message"]]))
        if note:
            words += "\n\n" + note
        turn["words"] = words
        job = self.job(turn["id"])
        system = agent.get("system", {})
        write(job, {"url": agent.get("env", {}).get("ANTHROPIC_BASE_URL", "http://stub:8765"),
                    "model": agent.get("model") or "claude-stub",
                    "work": agent.get("work"),
                    "system": system.get("extend") or system.get("replace") or "",
                    "messages": talk["messages"] + [{"role": "user", "content": words}]})
        if os.path.exists(job + ".answer"):
            os.unlink(job + ".answer")
        child = subprocess.Popen([sys.executable, os.path.abspath(__file__), "ask", job], start_new_session=True,
                                 stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.children[turn["id"]] = child
        turn["pid"] = child.pid
        turn["tries"] = turn.get("tries", 0) + 1
        for key in ("text", "why", "code", "usage"):
            turn.pop(key, None)
        self.tell(turn, "asked")

    def look(self):
        """Ends what has ended and starts what waits, one turn of a talk at a time."""
        busy = set()
        for turn in self.kept["turns"].values():
            if turn["state"] != "asked":
                continue
            alive = self.alive(turn)
            result = read(self.job(turn["id"]) + ".answer")
            if result is None and alive:
                busy.add((turn["agent"], turn["talk"]))
            elif result is None:
                self.tell(turn, "cut")
            elif "text" in result:
                self.talk(turn)["messages"] += [{"role": "user", "content": turn["words"]},
                                                {"role": "assistant", "content": result["text"]}]
                self.tell(turn, "answered", text=result["text"], usage=result["usage"])
            else:
                self.tell(turn, "failed", why=result["code"], code=result["code"])
        for turn in list(self.kept["turns"].values()):
            if turn["state"] == "waiting" and (turn["agent"], turn["talk"]) not in busy:
                busy.add((turn["agent"], turn["talk"]))
                self.start(turn)

    def stop(self, turn, why=None):
        at_work = turn["state"] == "asked" and self.alive(turn)
        if turn["state"] in ("waiting", "asked", "cut"):
            self.tell(turn, "stopped", why=why)
        if at_work:  # Told once more when the console has really ended.
            os.killpg(turn["pid"], signal.SIGKILL)
            self.tell(turn, "stopped")

    def seen(self, turn):
        shown = ("id", "state", "n", "text", "talk", "why", "code", "tries", "usage")
        return {k: turn[k] for k in shown if turn.get(k) is not None}

    def printed(self, key, words):
        self.consoles[key].append(words)
        self.changed.notify_all()

    def at_work(self, key):
        turns = self.kept["turns"].values()
        return next((t["id"] for t in turns if (t["agent"], t["talk"]) == key and t["state"] == "asked"), None)

    def terminals(self, method, parts, query, sent):
        turn_of = lambda key: {"turn": self.at_work(key)} if self.at_work(key) else {}
        if parts[0] == "terminals":
            key = (parts[1], parts[2])
            up = key in self.consoles
            if method == "GET":
                screen = "".join(self.consoles.get(key, []))[-4000:]
                return 200, {"state": "live" if up else "down", "screen": screen, **turn_of(key)}
            if parts[3:] == ["keys"]:
                if not up:
                    return 409, {"refused": "not_now", "why": "no console"}
                self.printed(key, sent["keys"].replace("\r", "\r\n"))
                return 200, {}
            if parts[1] not in self.kept["agents"]:
                return 409, {"refused": "no_agent", "why": "not declared"}
            if not up:
                if sent.get("start") is False:
                    return 409, {"refused": "not_now", "why": "no console"}
                self.consoles[key] = ["console of %s %s\r\n$ " % key]
            for view in self.views.values():
                if view["key"] == key:
                    view["ended"] = "taken_over"
            id = "v%d-%d" % (os.getpid(), len(self.views) + 1)
            self.views[id] = {"key": key, "write": sent.get("write"), "ended": None}
            self.changed.notify_all()
            return 200, {"view": id, "n": 0}
        view = self.views.get(parts[1])
        if not view:
            return 404, {}
        key = view["key"]
        if method == "DELETE":
            del self.views[parts[1]]
            return 200, {}
        if parts[2:] == ["keys"]:
            if not view["write"] or view["ended"]:
                return 409, {"refused": "not_now", "why": "this view does not type"}
            self.printed(key, sent["keys"].replace("\r", "\r\n$ "))
            return 200, {}
        if parts[2:] == ["size"]:
            return 200, {}
        after = int(query.get("after", ["0"])[0])
        until = time.time() + min(int(query.get("wait", ["0"])[0]), 25000) / 1000
        while after >= len(self.consoles[key]) and not view["ended"] and time.time() < until:
            self.changed.wait(0.1)
        if view["ended"]:
            return 200, {"n": after, "state": "ended", "why": view["ended"]}
        pieces = self.consoles[key]
        data = "".join(pieces[after:])
        return 200, {"n": len(pieces), "state": "live", **({"data": data} if data else {}), **turn_of(key)}

    def answer(self, method, path, query, sent):
        if path == "/ready":
            return 200, {}
        parts = path.split("/")[2:]
        if parts and parts[0] in ("terminals", "views"):
            return self.terminals(method, parts, query, sent)
        turns = self.kept["turns"]
        if parts == ["hello"]:
            console = {"console": "claude_code", "version": "0", "system": ["extend", "replace"], "apart": True,
                       "terminal": True}
            return 200, {"protocol": 1, "version": "0.0.0-stand-in", "run": str(os.getpid()), "consoles": [console]}
        if parts == ["events"]:
            after = int(query.get("after", ["0"])[0])
            after = 0 if after > self.kept["n"] else after
            until = time.time() + min(int(query.get("wait", ["0"])[0]), 25000) / 1000
            while True:
                self.look()
                news = sorted((t for t in turns.values() if t["n"] > after), key=lambda t: t["n"])[:500]
                if news or time.time() >= until:
                    break
                self.changed.wait(0.1)
            told = [{"n": t["n"], "turn": t["id"], "state": t["state"]} for t in news]
            return 200, {"n": told[-1]["n"] if told else after, "turns": told}
        self.look()
        if method == "PUT" and len(parts) == 2 and parts[0] == "agents":
            for name in ("HOME", "CLAUDE_CONFIG_DIR"):  # The program's own to set, from `home`.
                if name in sent.get("env", {}):
                    return 400, {"refused": "malformed", "why": name + " is no name for a value"}
            self.kept["agents"][parts[1]] = sent
            self.save()
            return 200, {}
        if method == "PUT" and len(parts) == 3 and parts[0] == "agents" and parts[2] == "floors":
            floors = self.kept["floors"].setdefault(parts[1], {})
            for key in ("life", "generation"):
                floors[key] = max(floors.get(key, 0), sent.get(key, 0))
            self.save()
            for turn in turns.values():
                if turn["agent"] == parts[1] and self.under_floors(turn):
                    self.stop(turn, "taken_back")
            return 200, {}
        if len(parts) < 2 or parts[0] != "turns":
            return 404, {}
        turn = turns.get(parts[1])
        if method == "PUT":
            if turn and turn["message"] != sent["message"]:
                return 409, {"refused": "another_request", "why": "other words"}
            if not turn:
                if sent["agent"] not in self.kept["agents"]:
                    return 409, {"refused": "no_agent", "why": "not declared"}
                turn = turns[parts[1]] = {"id": parts[1], "n": 0, "state": "waiting", **sent}
                self.tell(turn, "waiting")
                if self.under_floors(turn):
                    self.stop(turn, "taken_back")
                self.look()
            return 200, self.seen(turn)
        if not turn:
            return 404, {}
        if method == "POST" and parts[2:] == ["again"]:
            if turn["state"] not in ("cut", "failed"):
                return 409, {"refused": "unproven", "why": "only from cut and failed"}
            self.start(turn, sent.get("note") if sent else None)
        elif method == "POST" and parts[2:] == ["stop"]:
            self.stop(turn)
        return 200, self.seen(turn)


class Ask(BaseHTTPRequestHandler):
    def do(self):
        url = urlsplit(self.path)
        length = int(self.headers.get("content-length") or 0)
        sent = json.loads(self.rfile.read(length)) if length else None
        with state.changed:
            status, said = state.answer(self.command, url.path, parse_qs(url.query), sent)
        body = json.dumps(said).encode()
        self.send_response(status)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    do_GET = do_PUT = do_POST = do_DELETE = do

    def address_string(self):
        return "ship"

    def log_message(self, *_):
        pass


def leave(*_):
    print("aicore stand-in: SIGTERM", file=sys.stderr, flush=True)
    os.unlink(path)
    os._exit(0)


if sys.argv[1:2] == ["ask"]:
    ask(sys.argv[2])
    sys.exit()

os.makedirs(folder, mode=0o700, exist_ok=True)
path = os.path.join(folder, "socket")
state = State()
signal.signal(signal.SIGTERM, leave)
if os.path.exists(path):
    os.unlink(path)


class Server(socketserver.ThreadingUnixStreamServer):
    daemon_threads = True


server = Server(path, Ask)
os.chmod(path, 0o600)
server.serve_forever()
