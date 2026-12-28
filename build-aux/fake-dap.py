#!/usr/bin/env python3
"""lldb-dap for the drills and tests, which need no debugger installed: answers in the shape and
order lldb-dap 21.1.8 gave for a small Rust program (recorded 2026-12-28).

The program is `src/main.rs` of the folder it is launched in, with a `double(value)` that sets
`twice`. A program stops at the first breakpoint set in it, a test at its panic, where the panic's
breakpoint is set, and each then runs for real in the terminal the window opens, its exit code
reported. Before that nothing of it has run, so what a stop shows is this script's.
"""

import json
import os
import shutil
import subprocess
import sys
import tempfile

RUSTC = "/rustc/0000000000000000000000000000000000000000/library"


def run_in_terminal(folder, argv):
    """The program's side: wait to be let go, run it, hand its exit code back."""
    with open(os.path.join(folder, "go")) as go:
        if go.read() != "run":
            sys.exit(143)
    code = subprocess.call(argv)
    with open(os.path.join(folder, "code"), "w") as out:
        out.write(str(code))
    sys.exit(code)


class Adapter:
    def __init__(self):
        self.folder = tempfile.mkdtemp(prefix="fake-dap-")
        for name in ("go", "code"):
            os.mkfifo(os.path.join(self.folder, name))
        self.seq = 0
        self.ids = 0
        self.launch = {}
        self.launched = None
        self.breakpoints = []
        self.panic = None
        self.panicked = False
        self.listed = False
        self.line = 0
        self.stepped = False
        self.answers = 0

    # ---------------------------------------------------------------- the wire

    def send(self, message):
        self.seq += 1
        body = json.dumps({"seq": self.seq, **message}).encode()
        sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
        sys.stdout.buffer.flush()

    def event(self, event, **body):
        self.send({"type": "event", "event": event, "body": body})

    def answer(self, request, **body):
        self.respond(request, success=True, body=body)

    def respond(self, request, **rest):
        self.send(
            {"type": "response", "request_seq": request["seq"], "command": request["command"], **rest}
        )

    def serve(self):
        while True:
            length = 0
            while (line := sys.stdin.buffer.readline()) not in (b"\r\n", b""):
                name, _, value = line.partition(b":")
                if name.lower() == b"content-length":
                    length = int(value)
            if not line:
                return
            message = json.loads(sys.stdin.buffer.read(length))
            if message["type"] == "response":
                self.in_terminal()
            else:
                getattr(self, "on_" + message["command"])(message, message.get("arguments", {}))

    # ---------------------------------------------------------------- the start

    def on_initialize(self, request, _):
        filters = [{"filter": "cpp_catch", "label": "C++ Catch"}, {"filter": "cpp_throw", "label": "C++ Throw"}]
        self.answer(
            request,
            **{"$__lldb_version": "lldb version 21.1.8"},
            exceptionBreakpointFilters=filters,
            supportsConditionalBreakpoints=True,
            supportsHitConditionalBreakpoints=True,
            supportsLogPoints=True,
        )

    def on_launch(self, request, arguments):
        self.launch, self.launched = arguments, request
        for command in arguments["initCommands"]:
            if not command.startswith("?"):
                self.event("output", category="console", output="(lldb) %s\n" % command)
        self.event("output", category="important", output="lldb has no plugin for Rust\n")
        helper = [sys.executable, os.path.abspath(__file__), "--run", self.folder]
        self.send(
            {
                "type": "request",
                "command": "runInTerminal",
                "arguments": {
                    "kind": "integrated",
                    "cwd": arguments["cwd"],
                    "args": helper + [arguments["program"]] + arguments["args"],
                    "env": dict(entry.split("=", 1) for entry in arguments["env"]),
                },
            }
        )

    def in_terminal(self):
        # `launch` is answered ahead of the breakpoints, which only `initialized` asks for.
        self.answer(self.launched)
        self.event("initialized")

    def on_setBreakpoints(self, request, arguments):
        self.breakpoints = [
            {"id": self.id(), "line": asked["line"], "verified": True}
            for asked in arguments["breakpoints"]
        ]
        self.answer(request, breakpoints=self.breakpoints)

    def on_setFunctionBreakpoints(self, request, arguments):
        held = [{"id": self.id(), "verified": True} for _ in arguments["breakpoints"]]
        self.panic = held[0]["id"] if held else None
        self.answer(request, breakpoints=held)

    def id(self):
        self.ids += 1
        return self.ids

    def on_configurationDone(self, request, _):
        self.answer(request)
        if self.breakpoints and not self.is_test():
            self.line = self.breakpoints[0]["line"]
            self.stopped("breakpoint", "breakpoint %d.1" % self.breakpoints[0]["id"])
        else:
            self.go_on()

    # ---------------------------------------------------------------- moving

    def is_test(self):
        return "--exact" in self.launch["args"]

    def stopped(self, reason, description):
        thread = 2 if self.panicked else 1
        self.event(
            "stopped", reason=reason, description=description, threadId=thread, allThreadsStopped=True
        )

    def go_on(self):
        """To the panic of a test, else to the end."""
        if self.is_test() and self.panic and not self.panicked:
            self.panicked = True
            self.stopped("breakpoint", "breakpoint %d.1" % self.panic)
            return
        with open(os.path.join(self.folder, "go"), "w") as go:
            go.write("run")
        with open(os.path.join(self.folder, "code")) as code:
            self.event("exited", exitCode=int(code.read()))
        self.event("terminated")

    def on_continue(self, request, _):
        self.answer(request, allThreadsContinued=True)
        self.event("continued", threadId=1, allThreadsContinued=True)
        self.go_on()

    def on_next(self, request, _):
        self.answer(request)
        self.line, self.stepped = self.line + 1, True
        self.stopped("step", "step over")

    def on_disconnect(self, request, _):
        # Still waiting to run it, the helper is told not to; one that has run listens no more.
        try:
            go = os.open(os.path.join(self.folder, "go"), os.O_WRONLY | os.O_NONBLOCK)
            os.write(go, b"stop")
            os.close(go)
        except OSError:
            pass
        self.answer(request)

    # ---------------------------------------------------------------- a stop

    def on_threads(self, request, _):
        threads = [{"id": 1, "name": "demo"}]
        # The first answer is the threads the program started with, whenever it is asked for.
        if self.panicked and self.listed:
            threads.append({"id": 2, "name": "tests::doubles"})
        self.listed = True
        self.answer(request, threads=threads)

    def on_stackTrace(self, request, _):
        source = os.path.join(self.launch["cwd"], "src/main.rs")
        std = ("std::rt::lang_start", RUSTC + "/std/src/rt.rs", 206)
        if self.panicked:
            with open(source) as text:
                failing = [n for n, line in enumerate(text, 1) if "assert_eq!(four" in line][0]
            calls = [
                ("__rustc::rust_panic", RUSTC + "/std/src/panicking.rs", 887),
                ("demo::tests::doubles", source, failing),
                std,
            ]
        else:
            calls = [("demo::double", source, self.line), ("demo::main", source, 7), std]
        # glibc's own path, relative to where glibc was built.
        calls.append(("__libc_start_main_impl", "csu/../csu/libc-start.c", 360))
        frames = [
            {"id": id, "name": name, "line": line, "column": 5, "source": {"path": path}}
            for id, (name, path, line) in enumerate(calls, 1)
        ]
        self.answer(request, stackFrames=frames)

    def locals(self):
        return {"value": 21, **({"twice": 42} if self.stepped else {})} if not self.panicked else {}

    def on_scopes(self, request, _):
        scopes = [
            {"name": name, "variablesReference": reference, "expensive": False}
            for reference, name in enumerate(("Locals", "Globals", "Registers"), 1)
        ]
        self.answer(request, scopes=scopes)

    def on_variables(self, request, arguments):
        # Of the scopes only Locals is to be listed unasked.
        listed = self.locals() if arguments["variablesReference"] == 1 else {"rax": 0}
        variables = [
            {"name": name, "value": str(value), "type": "int", "variablesReference": 0}
            for name, value in listed.items()
        ]
        self.answer(request, variables=variables)

    def on_evaluate(self, request, arguments):
        expression = arguments["expression"]
        try:
            value = eval(expression, {"__builtins__": {}}, self.locals())
        except Exception:
            why = "error: use of undeclared identifier '%s'" % expression
            return self.respond(request, success=False, message=why, body={})
        result = str(value)
        if arguments["context"] == "repl":
            result = "(int) $%d = %s" % (self.answers, result)
            self.answers += 1
        self.answer(request, result=result, type="int", variablesReference=0)

    def on_completions(self, request, arguments):
        # No `length`, as lldb-dap 21 sends none.
        typed = arguments["text"][: arguments["column"] - 1]
        targets = [
            {"label": name + " -- int", "text": name}
            for name in self.locals()
            if name.startswith(typed)
        ]
        self.answer(request, targets=targets)


if __name__ == "__main__":
    if sys.argv[1:2] == ["--run"]:
        run_in_terminal(sys.argv[2], sys.argv[3:])
    adapter = Adapter()
    adapter.serve()
    shutil.rmtree(adapter.folder)
