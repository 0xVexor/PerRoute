use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

/// Lightweight local TCP relay that prepends Outline `?prefix=` obfuscation bytes once per
/// upstream TCP connection so standard `xray` Shadowsocks can connect to Outline prefixed nodes.
pub struct OutlinePrefixBridge {
    port: u16,
    stop_flag: Arc<AtomicBool>,
}

impl OutlinePrefixBridge {
    pub fn start(upstream_host: &str, upstream_port: u16, prefix_bytes: Vec<u8>) -> Result<Self, String> {
        let mut endpoints: Vec<SocketAddr> = Vec::new();
        if let Ok(ip) = upstream_host.trim().parse::<std::net::IpAddr>() {
            endpoints.push(SocketAddr::new(ip, upstream_port));
        } else {
            let resolved = crate::probe::resolve_host_endpoints_timeout(upstream_host, upstream_port, 1500);
            for (ip_str, port) in resolved {
                if let Ok(ip) = ip_str.parse::<std::net::IpAddr>() {
                    let sa = SocketAddr::new(ip, port);
                    if !endpoints.contains(&sa) {
                        endpoints.push(sa);
                    }
                }
            }
            if endpoints.is_empty() {
                if let Ok(addrs) = (upstream_host, upstream_port).to_socket_addrs() {
                    for sa in addrs {
                        if !endpoints.contains(&sa) {
                            endpoints.push(sa);
                        }
                    }
                }
            }
        }
        if endpoints.is_empty() {
            return Err(format!("Unable to resolve Outline upstream host '{upstream_host}'"));
        }
        Self::start_resolved(endpoints, prefix_bytes)
    }

    pub fn start_resolved(endpoints: Vec<SocketAddr>, prefix_bytes: Vec<u8>) -> Result<Self, String> {
        if endpoints.is_empty() {
            return Err("No upstream endpoints supplied to Outline prefix bridge".into());
        }
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|e| format!("Failed binding Outline prefix bridge: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("Prefix bridge addr error: {e}"))?
            .port();
        let _ = listener.set_nonblocking(true);

        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);
        let endpoints_arc = Arc::new(endpoints);
        let preferred_idx = Arc::new(AtomicUsize::new(0));
        let prefix = Arc::new(prefix_bytes);

        thread::spawn(move || {
            while !stop_clone.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((client, _)) => {
                        let _ = client.set_nonblocking(false);
                        let eps_c = Arc::clone(&endpoints_arc);
                        let pref_idx_c = Arc::clone(&preferred_idx);
                        let prefix_c = Arc::clone(&prefix);
                        thread::spawn(move || {
                            let _ = relay_connection(client, &eps_c, &pref_idx_c, &prefix_c);
                        });
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(25));
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self { port, stop_flag })
    }

    pub fn local_port(&self) -> u16 {
        self.port
    }
}

impl Drop for OutlinePrefixBridge {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
    }
}

pub fn decode_prefix_bytes(prefix_hex: Option<&str>, fallback_latin1: Option<&str>) -> Option<Vec<u8>> {
    if let Some(hex) = prefix_hex.map(str::trim).filter(|s| !s.is_empty() && s.len() % 2 == 0) {
        let mut out = Vec::with_capacity(hex.len() / 2);
        let bytes = hex.as_bytes();
        let mut ok = true;
        for pair in bytes.chunks_exact(2) {
            let Ok(s) = std::str::from_utf8(pair) else { ok = false; break; };
            let Ok(b) = u8::from_str_radix(s, 16) else { ok = false; break; };
            out.push(b);
        }
        if ok && !out.is_empty() {
            return Some(out);
        }
    }
    if let Some(raw) = fallback_latin1.filter(|s| !s.is_empty()) {
        // Recover single-byte codepoints (e.g. \u{00a8} saved before prefix_hex existed) cleanly
        let out: Vec<u8> = raw
            .chars()
            .map(|c| if (c as u32) <= 0xFF { c as u8 } else { 0xA8 })
            .collect();
        if !out.is_empty() {
            return Some(out);
        }
    }
    None
}

fn connect_upstream_with_failover(
    endpoints: &[SocketAddr],
    preferred_idx: &AtomicUsize,
) -> std::io::Result<TcpStream> {
    let len = endpoints.len();
    let start = preferred_idx.load(Ordering::Relaxed) % len;
    let dial_timeout = if len > 1 {
        Duration::from_millis(1600)
    } else {
        Duration::from_millis(3500)
    };
    let mut last_err = std::io::Error::new(std::io::ErrorKind::NotConnected, "No endpoints");
    for offset in 0..len {
        let idx = (start + offset) % len;
        match TcpStream::connect_timeout(&endpoints[idx], dial_timeout) {
            Ok(stream) => {
                if offset > 0 {
                    preferred_idx.store(idx, Ordering::Relaxed);
                }
                return Ok(stream);
            }
            Err(err) => {
                last_err = err;
            }
        }
    }
    Err(last_err)
}

fn relay_connection(
    mut client: TcpStream,
    endpoints: &[SocketAddr],
    preferred_idx: &AtomicUsize,
    prefix: &[u8],
) -> std::io::Result<()> {
    let mut upstream = connect_upstream_with_failover(endpoints, preferred_idx)?;
    let _ = client.set_nodelay(true);
    let _ = upstream.set_nodelay(true);

    let mut client_r = client.try_clone()?;
    let mut upstream_w = upstream.try_clone()?;
    let prefix_owned = prefix.to_vec();

    let up_thread = thread::spawn(move || {
        let mut buf = [0u8; 16384];
        let mut pending_prefix = if prefix_owned.is_empty() { None } else { Some(prefix_owned) };
        while let Ok(n) = client_r.read(&mut buf) {
            if n == 0 {
                break;
            }
            if let Some(pref) = pending_prefix.take() {
                let mut combined = Vec::with_capacity(pref.len() + n);
                combined.extend_from_slice(&pref);
                combined.extend_from_slice(&buf[..n]);
                if upstream_w.write_all(&combined).is_err() {
                    break;
                }
            } else if upstream_w.write_all(&buf[..n]).is_err() {
                break;
            }
        }
        let _ = upstream_w.shutdown(Shutdown::Write);
    });

    let mut buf = [0u8; 16384];
    while let Ok(n) = upstream.read(&mut buf) {
        if n == 0 || client.write_all(&buf[..n]).is_err() {
            break;
        }
    }
    let _ = client.shutdown(Shutdown::Write);
    let _ = up_thread.join();
    Ok(())
}
