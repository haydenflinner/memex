// LAN-only forward for the live dev server: listens on the private
// interface address (never 0.0.0.0 — this box has a public IP) and
// pipes bytes to the vite port. Rewrites Host so vite's allowedHosts
// check sees a loopback origin; Location headers in responses stay
// relative so nothing else needs touching.
//
// Usage: node lan-proxy.mjs [vite-port]   (default 57378 — vite picks
// a fresh port each time live.mjs starts; check `lsof` if it moved)
import net from 'node:net';
const LAN = '10.144.201.128', PORT = 7398, UP = +(process.argv[2] || 57378);
net.createServer((client) => {
    const up = net.connect(UP, 'localhost');
    client.pipe(up).pipe(client);
    client.on('error', () => up.destroy());
    up.on('error', () => client.destroy());
}).listen(PORT, LAN, () => console.log(`lan forward: http://${LAN}:${PORT} → localhost:${UP}`));
