#!/usr/bin/env python3
"""Gate: cancelling a long wait releases the space for the lease holder and others.

Agent A claims a lease and starts long operations (`wait`, `act` with a never-matching
wait and a `plan`) from a separate client. `cancel` from a third client must abort
them promptly with CANCELLED / PLAN_CANCELLED. After cancellation the space must not
stay blocked: status answers, A can mutate immediately with its token, B is still
rejected while A's lease is alive, A can release, and B can then claim and act.
Also: a lease whose TTL expires during a long wait does not keep the space locked.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug DISPLAY=${DISPLAY:-:1}
  python3 examples/gate_s2_cancel_lease.py $PWD/target/debug/nautaz
"""
import threading
import time

from gate_common import Daemon, Fixture, run_gate

PAGE = "<!doctype html><meta charset='utf-8'><title>Cancel</title><p id='ready'>ready</p><input aria-label='x'>"


class Background:
    def __init__(self, daemon, method, params):
        self.reply = None
        self.started = time.monotonic()
        self.finished = None

        def run():
            self.reply = daemon.raw(method, params, timeout=60)
            self.finished = time.monotonic()

        self.thread = threading.Thread(target=run, daemon=True)
        self.thread.start()
        time.sleep(0.4)

    def join(self, timeout=10):
        self.thread.join(timeout)
        return self.reply


def body(session, r):
    fx = Fixture({"/p": PAGE})
    d = Daemon(session)
    assert d.ready(), d.stderr_path.read_text()
    space = d.create_space(600, 400)
    try:
        d.goto(space, fx.base + "/p")
        lease = d.call("space.claim", {"space": space, "owner": "agent-a", "ttlMs": 60000})["lease"]

        for label, method, params, code in (
            ("wait", "wait", {"space": space, "condition": {"kind": "selector", "selector": "#never"}, "timeoutMs": 20000}, "CANCELLED"),
            ("act", "act", {"space": space, "lease": lease, "action": {"kind": "press", "key": "Tab"},
                            "wait": {"kind": "text", "text": "never-there"}, "timeoutMs": 20000}, "CANCELLED"),
            ("plan", "plan", {"space": space, "lease": lease, "deadlineMs": 20000, "steps": [
                {"op": "wait", "condition": {"kind": "selector", "selector": "#never"}, "timeoutMs": 20000},
                {"op": "navigate", "url": fx.base + "/p?after-cancel"}]}, "PLAN_CANCELLED"),
        ):
            job = Background(d, method, params)
            t0 = time.monotonic()
            cancelled = d.call("cancel", {"space": space, "reason": f"gate {label}"})
            cancel_rtt = time.monotonic() - t0
            reply = job.join()
            abort = (job.finished or 1e9) - t0
            if method == "plan":
                got = reply and reply.get("ok") and reply["result"].get("planError", {}).get("code")
            else:
                got = reply and not reply.get("ok") and reply["error"].get("code")
            r.check(f"cancel {label}: cancel answers while the op is in flight (<1 s)",
                    cancelled.get("cancelled") is True and cancel_rtt < 1.0, {"rtt": round(cancel_rtt, 3), "reply": cancelled})
            r.check(f"cancel {label}: op aborts with {code} promptly (<1 s)", got == code and abort < 1.0,
                    {"abort_s": round(abort, 3), "reply": reply})
            print(f"timing: {label} cancel={cancel_rtt:.3f}s abort={abort:.3f}s")
            t1 = time.monotonic()
            status = d.status(space)
            r.check(f"cancel {label}: space answers status right after (<1 s)", time.monotonic() - t1 < 1.0)
            r.check(f"cancel {label}: lease is still held by A (cancel does not steal ownership)",
                    status.get("leaseOwner") == "agent-a", status.get("leaseOwner"))
            ok, res = d.try_call("act", {"space": space, "lease": lease, "action": {"kind": "press", "key": "Tab"},
                                         "wait": {"kind": "selector", "selector": "#ready"}, "timeoutMs": 3000})
            r.check(f"cancel {label}: A can act immediately with its lease", ok and res["wait"]["matched"], res)
        r.check("plan cancel: later steps did not run", not fx.hits("/p") or all("after-cancel" not in str(h["query"]) and h["query"] == {} for h in fx.hits("/p")),
                [h["query"] for h in fx.hits("/p")])

        b_denied = d.try_call("navigate", {"space": space, "url": fx.base + "/p"})
        r.check("B without lease is still rejected while A's lease lives (LEASE_REQUIRED)",
                not b_denied[0] and b_denied[1].get("code") == "LEASE_REQUIRED", b_denied)
        b_claim = d.try_call("space.claim", {"space": space, "owner": "agent-b"})
        r.check("B cannot claim while A holds it (LEASE_BUSY)", not b_claim[0] and b_claim[1].get("code") == "LEASE_BUSY", b_claim)
        released = d.call("space.release", {"space": space, "lease": lease})
        r.check("A releases after cancellation", released.get("released") is True, released)
        b_lease = d.try_call("space.claim", {"space": space, "owner": "agent-b"})
        r.check("B claims after A's release", b_lease[0] and b_lease[1].get("owner") == "agent-b", b_lease)
        ok, res = d.try_call("act", {"space": space, "lease": b_lease[1]["lease"], "action": {"kind": "press", "key": "Tab"},
                                     "wait": {"kind": "selector", "selector": "#ready"}, "timeoutMs": 3000})
        r.check("B acts with its new lease", ok, res)
        d.call("space.release", {"space": space, "lease": b_lease[1]["lease"]})

        # TTL expiry during a long wait: the expired lease must not keep the space locked.
        short = d.call("space.claim", {"space": space, "owner": "agent-short", "ttlMs": 500})["lease"]
        job = Background(d, "wait", {"space": space, "condition": {"kind": "selector", "selector": "#never"}, "timeoutMs": 20000})
        time.sleep(0.4)
        d.call("cancel", {"space": space})
        job.join()
        status = d.status(space)
        r.check("TTL lease expired during the cancelled wait is not reported", status.get("leaseOwner") is None, status.get("leaseOwner"))
        other = d.try_call("space.claim", {"space": space, "owner": "agent-c"})
        r.check("another agent can claim after the TTL lease expired", other[0], other)
        assert short

        # Global cancel (no space) also aborts and leaves the space usable.
        job = Background(d, "wait", {"space": space, "condition": {"kind": "selector", "selector": "#never"}, "timeoutMs": 20000})
        g = d.call("cancel", {})
        reply = job.join()
        r.check("global cancel aborts an in-flight wait", reply and not reply["ok"] and reply["error"]["code"] == "CANCELLED", reply)
        later = d.try_call("wait", {"space": space, "condition": {"kind": "selector", "selector": "#ready"}, "timeoutMs": 2000})
        r.check("a wait after global cancel runs normally", later[0] and later[1]["matched"], later)
        assert g
    finally:
        d.shutdown()
        fx.close()


if __name__ == "__main__":
    run_gate("cancel-lease", body)
