"""Udaje Tune Center: wysyla przykladowe odczyty i odbiera dotyk z panelu.

Uzycie:  python symulator.py COMx [--alarm]
Nie czyta prawdziwych czujnikow i nie steruje wentylatorami komputera.
"""
import json, random, sys, time
import serial

FANS = [("top", "TOP", 20, 1400), ("cpu", "CPU", 20, 2000), ("gpu", "GPU", 30, 3000)]
PROFILES = {"cichy": ("Cichy", [30, 30, 35]), "balans": ("Balans", [45, 50, 55]), "turbo": ("Turbo", [100, 100, 100])}
LAYOUT = {
    "t": "layout",
    "slots": [
        {"label": "CPU", "unit": "°C", "warn": 80, "min": 30, "max": 95, "fan": 1},
        {"label": "GPU", "unit": "°C", "warn": 80, "min": 30, "max": 95, "fan": 2},
        {"label": "FPS"},
        {"label": "1% low"},
        {"label": "VRAM", "unit": "GB", "dec": 1},
        {"label": "Wentylator TOP", "unit": "RPM"},
    ],
    "fans": [{"id": i, "name": n, "min": m} for i, n, m, _ in FANS],
    "profiles": [{"id": k, "name": v[0]} for k, v in PROFILES.items()],
}


class Sim:
    def __init__(self):
        self.profile, self.manual, self.pct = "cichy", False, list(PROFILES["cichy"][1])
        self.cpu, self.gpu = 56.0, 78.0

    def step(self):
        self.cpu += (64 - self.pct[1] * .2 - self.pct[0] * .05 - self.cpu) * .12 + random.uniform(-.7, .7)
        self.gpu += (94 - self.pct[2] * .3 - self.pct[0] * .05 - self.gpu) * .12 + random.uniform(-.7, .7)

    def alarm(self):
        """Z opcja --alarm czerwony wyglad wlacza sie co 10 s na 10 s."""
        return "Karta graficzna" if "--alarm" in sys.argv and int(time.monotonic()) // 10 % 2 else ""

    def data(self):
        rpm = [round(f[3] * p / 1000) * 10 for f, p in zip(FANS, self.pct)]
        fps = random.randint(140, 148)
        return {"t": "data", "v": [round(self.cpu, 1), round(self.gpu, 1), fps, round(fps * .68), 9.8, rpm[0]],
                "load": [random.randint(36, 44), random.randint(95, 99)],
                "fans": [[p, r] for p, r in zip(self.pct, rpm)], "profile": self.profile, "manual": self.manual,
                "alarm": self.alarm()}

    def command(self, m):
        """Zwraca True, gdy komenda byla poprawna."""
        if m.get("cmd") == "profile" and m.get("id") in PROFILES:
            self.profile, self.manual, self.pct = m["id"], False, list(PROFILES[m["id"]][1])
            return True
        if m.get("cmd") == "fan" and isinstance(m.get("pct"), int):
            for i, f in enumerate(FANS):
                if f[0] == m.get("id"):
                    self.pct[i], self.manual = max(f[2], min(100, m["pct"])), True
                    return True
        return False


def main():
    if len(sys.argv) < 2 or sys.argv[1].startswith("-"):
        sys.exit("Podaj port panelu, np.: python symulator.py COM5 [--alarm]")
    port = serial.Serial()
    port.port, port.baudrate, port.timeout = sys.argv[1], 115200, .05
    port.dtr = port.rts = False   # bez tego otwarcie portu resetuje plytke
    port.open()

    def send(o):
        port.write((json.dumps(o, ensure_ascii=False, separators=(",", ":")) + "\n").encode())

    sim, nxt = Sim(), 0.0
    send(LAYOUT)
    print("Symulator dziala. Ctrl+C konczy.")
    buf = b""
    while True:
        buf += port.read(256)
        while b"\n" in buf:
            raw, buf = buf.split(b"\n", 1)
            text = raw.decode("utf-8", "replace").strip()
            if text:
                print("panel:", text)
            try:
                m = json.loads(text)
            except ValueError:
                continue
            if not isinstance(m, dict):
                continue
            if m.get("t") == "hello":
                send(LAYOUT)
                send(sim.data())
            elif sim.command(m):
                send(sim.data())
        if time.monotonic() >= nxt:
            nxt = time.monotonic() + 1
            sim.step()
            send(sim.data())


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        pass
