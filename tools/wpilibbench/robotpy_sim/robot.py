#!/usr/bin/env python3
"""RobotPy/WPILib desktop-sim control-loop probe.

A daemon input injector writes scripted joystick data through DriverStationSim
at a nominal 50 Hz. teleopPeriodic reads that input, evaluates the same toy
proportional control law as the Nina probe, writes a PWM output, and prints one
JSON row. This is a desktop sim measurement, not Systemcore hardware and not a
vendor motor controller.
"""

import json
import math
from collections import deque
import threading
import time

import wpilib
from wpilib.simulation import DriverStationSim, PWMSim

INPUTS = deque()
RUN_SECONDS = 10.0
PERIOD = 0.02


def input_injector():
    # Let the robot program finish startup before the driver station appears.
    time.sleep(0.75)
    DriverStationSim.setDsAttached(True)
    DriverStationSim.setAutonomous(False)
    DriverStationSim.setEnabled(True)
    DriverStationSim.setJoystickAxisCount(0, 2)
    t0 = time.perf_counter()
    seq = 0
    while time.perf_counter() - t0 < RUN_SECONDS:
        now = time.perf_counter()
        elapsed = now - t0
        square = 0.65 if int(elapsed / 2.5) % 2 == 0 else -0.65
        target = square + 0.02 * math.sin(seq * 0.37)
        # Axis 1 is a sequence acknowledgement channel in the same data
        # update. The robot accepts a target only when its encoded sequence
        # is visible.
        DriverStationSim.setJoystickAxis(0, 0, target)
        DriverStationSim.setJoystickAxis(0, 1, seq / 1000.0)
        # Publish the harness record before the HAL notification it belongs
        # to; a visible sequence can then never be missing from the queue.
        INPUTS.append((seq, now, target))
        DriverStationSim.notifyNewData()
        seq += 1
        time.sleep(max(0.0, t0 + seq * PERIOD - time.perf_counter()))


class BenchRobot(wpilib.TimedRobot):
    def robotInit(self):
        self.x = 0.0
        self.v = 0.0
        self.i = 0.0
        self.motor = wpilib.PWMSparkMax(0)
        self.motor_sim = PWMSim(0)
        self.stick = wpilib.Joystick(0)
        self.last_seq = -1
        self.rows = 0
        threading.Thread(target=input_injector, daemon=True).start()
        print(json.dumps({"event": "robotInit", "perf": time.perf_counter()}), flush=True)

    def teleopPeriodic(self):
        start = time.perf_counter()
        # Axis 1 carries the input sequence in the same DriverStation data
        # update. Consume only records whose sequence is visible in the HAL;
        # this separates true input-response rows from packet-stale rows.
        seq_read = int(round(self.stick.getRawAxis(1) * 1000.0))
        latest = None
        while INPUTS and INPUTS[0][0] <= seq_read:
            latest = INPUTS.popleft()
        if latest is None:
            print(json.dumps({
                "event": "periodic",
                "startPerf": start,
                "outputPerf": time.perf_counter(),
                "seqRead": seq_read,
            }), flush=True)
            return
        seq, input_perf, injected = latest
        target = self.stick.getRawAxis(0)
        err = target - self.x
        self.i += err * PERIOD
        u = max(-1.0, min(1.0, 2.8 * err + 0.35 * self.i))
        self.v += (4.0 * u - 1.2 * self.v) * PERIOD
        self.x += self.v * PERIOD
        self.motor.set(u)
        speed = self.motor_sim.getSpeed()
        end = time.perf_counter()
        self.rows += 1
        print(json.dumps({
            "event": "control",
            "seq": seq,
            "inputPerf": input_perf,
            "startPerf": start,
            "outputPerf": end,
            "targetInjected": injected,
            "targetRead": target,
            "seqRead": seq_read,
            "inputSequenceAge": seq_read - seq,
            "u": u,
            "pwmSpeed": speed,
            "x": self.x,
            "v": self.v,
        }), flush=True)


if __name__ == "__main__":
    wpilib.run(BenchRobot)
