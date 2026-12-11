"""RobotPy adapter for the paperbot proof gate.

This is deliberately a measurement adapter, not a WPILib robot program
shape claim. It implements the same control law, endpoint contract,
two-frame detection pipeline, integrator plant, and frozen input tape as
games/paperbot. The tape is indexed deterministically inside the sim so
trajectory equivalence is not confounded by DriverStation packet timing;
input-path latency remains a separate measurement.
"""

import json
import math
import os
import sys
import time
from collections import deque

import wpilib
from wpilib.simulation import DriverStationSim

DT = 0.02
PERCEPT_T = 0.04
OBS_STALE = 0.10
HB_TIMEOUT = 0.25
CMD_TTL = 0.08
KP = 5.0
MAX_V = 1.7
DEAD_BAND = 0.012

TAPE_PATH = os.environ.get(
    "PAPERBOT_TAPE",
    os.path.join(os.path.dirname(__file__), "..", "results", "paperbot-proof-input-tape-v1.json"),
)


def clamp(x, lo, hi):
    return min(hi, max(lo, x))


def load_tape():
    with open(TAPE_PATH, "r", encoding="utf-8") as f:
        tape = json.load(f)
    rows = tape["rows"]
    # The frozen tape stores a signed scalar target in [-1, 1]. Both
    # adapters map that same scalar stream onto the paper slider's [0,1]
    # position input; the mapping is part of the gate definition.
    return [(row["target"] + 1.0) / 2.0 for row in rows]


class PaperbotTapeRobot(wpilib.TimedRobot):
    def robotInit(self):
        DriverStationSim.setDsAttached(True)
        DriverStationSim.setAutonomous(False)
        DriverStationSim.setEnabled(True)
        DriverStationSim.notifyNewData()
        self.knobs = load_tape()
        self.t = 0.0
        self.frame = 0
        self.pipe = deque()
        self.obs = {"t": -1.0, "seq": 0, "knob": 0.5, "fresh": False}
        self.bot = {"x": 0.5, "v": 0.0, "last_seq": 0, "ack_seq": 0, "ack_note": "boot"}
        self.cmd_seq = 0
        self.rows = []
        print(f"PAPERBOT_TAPE_ROBOT_INIT {time.perf_counter_ns()}", flush=True)

    def control_step(self, obs, bot, now, seq):
        input_stale = (not obs["fresh"]) or now - obs["t"] > OBS_STALE
        # The nominal proof-tape run keeps lease/link/heartbeat healthy.
        # Fault-injection rows are a later gate extension, not hidden here.
        denied = input_stale
        if denied:
            return {"seq": seq, "writer": 0, "at": now, "due": now + CMD_TTL, "v": 0.0, "stop": True}
        err = obs["knob"] - bot["x"]
        v = clamp(err * KP, -MAX_V, MAX_V)
        if abs(v) < DEAD_BAND:
            v = 0.0
        return {"seq": seq, "writer": 0, "at": now, "due": now + CMD_TTL, "v": v, "stop": False}

    def endpoint_step(self, bot, cmd, now, dt):
        b = dict(bot)
        fresh_link = True  # link up and heartbeat age zero in the nominal tape run
        authorized = cmd["writer"] == 0
        sequenced = cmd["seq"] > b["last_seq"]
        alive = now <= cmd["due"]
        accept = (not cmd["stop"]) and fresh_link and authorized and sequenced and alive
        b["ack_seq"] = cmd["seq"]
        if accept:
            b["v"] = cmd["v"]
            b["last_seq"] = cmd["seq"]
            b["ack_note"] = "run"
        else:
            b["v"] = 0.0
            b["ack_note"] = "stop" if cmd["stop"] else "sequence"
        b["x"] = clamp(b["x"] + b["v"] * dt, 0.0, 1.0)
        return b

    def teleopPeriodic(self):
        self.t += DT
        self.frame += 1
        knob = self.knobs[min(self.frame - 1, len(self.knobs) - 1)]

        self.pipe.append({"t": self.t, "seq": self.frame, "knob": knob, "fresh": True})
        latest = self.obs
        while self.pipe and self.t - self.pipe[0]["t"] >= PERCEPT_T:
            latest = self.pipe.popleft()
        self.obs = dict(latest)
        self.obs["fresh"] = self.t - self.obs["t"] <= OBS_STALE

        self.cmd_seq += 1
        cmd = self.control_step(self.obs, self.bot, self.t, self.cmd_seq)
        self.bot = self.endpoint_step(self.bot, cmd, self.t, DT)
        row = {
            "frame": self.frame,
            "t": self.t,
            "obs_t": self.obs["t"],
            "knob": knob,
            "target": self.obs["knob"],
            "seq": cmd["seq"],
            "cmd_v": cmd["v"],
            "stop": cmd["stop"],
            "x": self.bot["x"],
            "bot_v": self.bot["v"],
            "ack": self.bot["ack_note"],
        }
        self.rows.append(row)
        print("PAPERBOT_ROW " + json.dumps(row, separators=(",", ":")), flush=True)
        if self.frame >= len(self.knobs):
            print("PAPERBOT_TAPE_DONE", flush=True)


if __name__ == "__main__":
    wpilib.run(PaperbotTapeRobot)
