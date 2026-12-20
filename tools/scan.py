#!/usr/bin/env python3
"""Read-only scan of the AB6's settings (GET group 0x1E, device 0x12, ids 0-255).
Sends only reads; an id the base doesn't have comes back as an 'unexpect cmd_index' log.
Usage: scan.py out.json   (quit Trim first: it holds the serial port)"""
import os, sys, termios, time, select, json, glob

def frame(group, dev, payload):
    body = bytes([len(payload), group, dev]) + bytes(payload)
    chk = (0x0D + 0x7E + sum(body)) & 0xFF
    out = bytearray([0x7E])
    for b in body + bytes([chk]):
        out.append(b)
        if b == 0x7E: out.append(0x7E)
    return bytes(out)

class Parser:
    def __init__(self): self.buf = bytearray(); self.frames = []
    def feed(self, data):
        self.buf += data
        while True:
            i = self.buf.find(0x7E)
            if i < 0: self.buf.clear(); return
            del self.buf[:i]
            # unstuff
            out = bytearray(); j = 1
            while j < len(self.buf) and len(out) < 3:
                b = self.buf[j]; j += 1
                if b == 0x7E:
                    if j < len(self.buf) and self.buf[j] == 0x7E: j += 1
                    else: break
                out.append(b)
            if len(out) < 3: return
            n = out[0]; need = 3 + n + 1
            while j < len(self.buf) and len(out) < need:
                b = self.buf[j]; j += 1
                if b == 0x7E:
                    if j < len(self.buf) and self.buf[j] == 0x7E: j += 1
                    else: out = None; break
                out.append(b)
            if out is None: del self.buf[:1]; continue
            if len(out) < need: return
            chk = (0x0D + 0x7E + sum(out[:-1])) & 0xFF
            if chk == out[-1]: self.frames.append(bytes(out[1:-1]))  # group, dev, payload
            del self.buf[:j]

port = (glob.glob('/dev/cu.usbmodem*') or [None])[0]
fd = os.open(port, os.O_RDWR | os.O_NOCTTY | os.O_NONBLOCK)
a = termios.tcgetattr(fd); a[0]=0; a[1]=0; a[2]=termios.CS8|termios.CREAD|termios.CLOCAL; a[3]=0; a[4]=a[5]=termios.B115200
termios.tcsetattr(fd, termios.TCSANOW, a)
p = Parser()
def pump(t):
    end = time.time() + t
    while time.time() < end:
        r,_,_ = select.select([fd],[],[],0.02)
        if r:
            try: p.feed(os.read(fd, 4096))
            except BlockingIOError: pass
pump(0.3); p.frames.clear()
found = {}
for cid in range(256):
    if cid == 0x7E: continue
    os.write(fd, frame(0x1E, 0x12, [cid]))
    end = time.time() + 0.35
    while time.time() < end and str(cid) not in found:
        pump(0.03)
        for f in p.frames:
            if f[0] == 0x9E and len(f) > 2 and f[2] == cid:
                found[str(cid)] = f[3:].hex()
        p.frames.clear()
os.close(fd)
json.dump(found, open(sys.argv[1], 'w'), indent=1)
print(len(found), 'ids')
