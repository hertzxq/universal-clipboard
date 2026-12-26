use crate::store::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use std::{
    fs::{self, File},
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

const PORT: u16 = 8787;
const CHUNK: usize = 60 * 1024;
const DISCOVER: &[u8] = b"Perekin/2 discover";
const HERE: &[u8] = b"Perekin/2 host";
pub type Status = Arc<Mutex<(String, Instant)>>;
fn status(s: &Status, msg: &str) {
    *s.lock().unwrap() = (msg.into(), Instant::now())
}

pub fn key(s: &str) -> Result<[u8; 32]> {
    B64.decode(s.trim())?
        .try_into()
        .map_err(|_| "Неверная длина кода".into())
}
pub fn new_code() -> String {
    B64.encode(random::<32>())
}
pub fn local_ip() -> Option<Ipv4Addr> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("192.0.2.1:80").ok()?;
    if let SocketAddr::V4(addr) = sock.local_addr().ok()? {
        Some(*addr.ip())
    } else {
        None
    }
}
fn write_frame(sock: &mut TcpStream, data: &[u8]) -> Result<()> {
    let len = u16::try_from(data.len())?;
    sock.write_all(&len.to_be_bytes())?;
    sock.write_all(data)?;
    Ok(())
}
fn frame<'a>(sock: &mut TcpStream, buf: &'a mut [u8]) -> Result<&'a [u8]> {
    let mut len = [0; 2];
    sock.read_exact(&mut len)?;
    let n = u16::from_be_bytes(len) as usize;
    let data = buf.get_mut(..n).ok_or("Слишком большой пакет")?;
    sock.read_exact(data)?;
    Ok(data)
}
struct Channel {
    socket: TcpStream,
    cipher: snow::TransportState,
    wire: Vec<u8>,
    plain: Vec<u8>,
}
impl Channel {
    fn open(mut socket: TcpStream, secret: &[u8; 32], client: bool) -> Result<Self> {
        socket.set_nodelay(true)?;
        socket.set_read_timeout(Some(Duration::from_secs(5)))?;
        socket.set_write_timeout(Some(Duration::from_secs(5)))?;
        let builder = snow::Builder::new("Noise_NNpsk0_25519_ChaChaPoly_BLAKE2s".parse()?)
            .prologue(b"perekin-sync-v2")
            .psk(0, secret);
        let mut state = if client {
            builder.build_initiator()?
        } else {
            builder.build_responder()?
        };
        let mut wire = vec![0; 65535];
        let mut plain = vec![0; 65535];
        while !state.is_handshake_finished() {
            if state.is_my_turn() {
                let n = state.write_message(&[], &mut wire)?;
                write_frame(&mut socket, &wire[..n])?;
            } else {
                state.read_message(frame(&mut socket, &mut wire)?, &mut plain)?;
            }
        }
        socket.set_read_timeout(Some(Duration::from_secs(60)))?;
        socket.set_write_timeout(Some(Duration::from_secs(60)))?;
        Ok(Self {
            socket,
            cipher: state.into_transport_mode()?,
            wire,
            plain,
        })
    }
    fn send(&mut self, bytes: &[u8]) -> Result<()> {
        let n = self.cipher.write_message(bytes, &mut self.wire)?;
        write_frame(&mut self.socket, &self.wire[..n])
    }
    fn recv(&mut self) -> Result<&[u8]> {
        let n = self
            .cipher
            .read_message(frame(&mut self.socket, &mut self.wire)?, &mut self.plain)?;
        Ok(&self.plain[..n])
    }
    fn expect(&mut self, want: &[u8]) -> Result<()> {
        if self.recv()? != want {
            return Err("Ошибка протокола".into());
        }
        Ok(())
    }
    // Deletions win even if both peers were offline when an item was removed.
    fn push(&mut self, store: &Store, s: &Status) -> Result<()> {
        for entry in fs::read_dir(store.0.join("removed"))? {
            let id = entry?.file_name().to_string_lossy().to_string();
            if valid(&id) {
                self.send(id.as_bytes())?
            }
        }
        self.send(b"end")?;
        let mut buf = vec![0; CHUNK];
        for item in store.list()? {
            self.send(&serde_json::to_vec(&item)?)?;
            match self.recv()? {
                b"skip" => continue,
                b"get" => (),
                _ => return Err("Ошибка ответа".into()),
            }
            let mut file = File::open(store.data(&item.id))?;
            let mut left = item.size;
            while left > 0 {
                let n = left.min(CHUNK as u64) as usize;
                file.read_exact(&mut buf[..n])?;
                self.send(&buf[..n])?;
                left -= n as u64;
                status(
                    s,
                    &format!(
                        "Отправка · {:.0}%",
                        100. - 100. * left as f64 / item.size as f64
                    ),
                );
            }
            self.expect(b"ok")?;
        }
        self.send(b"end")?;
        self.expect(b"done")
    }
    fn pull(&mut self, store: &Store, s: &Status) -> Result<()> {
        loop {
            let msg = self.recv()?;
            if msg == b"end" {
                break;
            }
            let id = std::str::from_utf8(msg)?;
            if !valid(id) {
                return Err("Некорректный ID".into());
            }
            if !store.removed(id) || store.data(id).exists() {
                store.delete(id)?;
            }
        }
        loop {
            let msg = self.recv()?;
            if msg == b"end" {
                return self.send(b"done");
            }
            let item: Item = serde_json::from_slice(msg)?;
            item.check()?;
            if store.removed(&item.id) || store.data(&item.id).exists() {
                self.send(b"skip")?;
                continue;
            }
            self.send(b"get")?;
            store.commit(&item, |file| {
                let mut left = item.size;
                while left > 0 {
                    let bytes = self.recv()?;
                    if bytes.is_empty() || bytes.len() as u64 > left {
                        return Err("Неверный размер".into());
                    }
                    file.write_all(bytes)?;
                    left -= bytes.len() as u64;
                    status(
                        s,
                        &format!(
                            "Приём · {:.0}%",
                            100. - 100. * left as f64 / item.size as f64
                        ),
                    );
                }
                Ok(())
            })?;
            self.send(b"ok")?;
        }
    }
}
pub fn sync(
    socket: TcpStream,
    secret: &[u8; 32],
    client: bool,
    store: &Store,
    s: &Status,
) -> Result<()> {
    let mut ch = Channel::open(socket, secret, client)?;
    // Keep idle checks independent of history size. Edits during a transfer
    // set the flag again so the next round always sees them.
    let result = (|| -> Result<()> {
        let dirty = store.needs_sync();
        ch.send(&[u8::from(dirty)])?;
        let remote = match ch.recv()? {
            [0] => false,
            [1] => true,
            _ => return Err("Ошибка протокола".into()),
        };
        if !dirty && !remote {
            return Ok(());
        }
        if client {
            ch.push(store, s)?;
            ch.pull(store, s)?;
        } else {
            ch.pull(store, s)?;
            ch.push(store, s)?;
        }
        Ok(())
    })();
    if let Err(e) = result {
        store.retry();
        return Err(e);
    }
    status(s, "Синхронизировано");
    Ok(())
}
fn lan(addr: SocketAddr) -> bool {
    matches!(addr,SocketAddr::V4(a) if a.ip().is_loopback()||a.ip().is_private()||a.ip().is_link_local())
}
pub fn serve(store: Store, secret: [u8; 32], s: Status) -> Result<()> {
    let bind = if std::env::args().any(|a| a == "--local") {
        Ipv4Addr::LOCALHOST
    } else {
        Ipv4Addr::UNSPECIFIED
    };
    let listener = TcpListener::bind((bind, PORT))?;
    thread::spawn(move || {
        if let Ok(sock) = UdpSocket::bind((bind, PORT)) {
            let mut buf = [0; 64];
            while let Ok((n, addr)) = sock.recv_from(&mut buf) {
                if lan(addr) && &buf[..n] == DISCOVER {
                    let _ = sock.send_to(HERE, addr);
                }
            }
        }
    });
    thread::spawn(move || {
        for conn in listener.incoming().flatten() {
            if conn.peer_addr().is_ok_and(lan) && sync(conn, &secret, false, &store, &s).is_err() {
                status(&s, "Соединение прервано")
            }
        }
    });
    Ok(())
}
fn find() -> Option<Ipv4Addr> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.set_broadcast(true).ok()?;
    sock.set_read_timeout(Some(Duration::from_millis(900)))
        .ok()?;
    sock.send_to(DISCOVER, (Ipv4Addr::BROADCAST, PORT)).ok()?;
    let mut buf = [0; 64];
    let (n, addr) = sock.recv_from(&mut buf).ok()?;
    if lan(addr) && &buf[..n] == HERE {
        if let SocketAddr::V4(a) = addr {
            return Some(*a.ip());
        }
    }
    None
}
pub fn follow(store: Store, secret: [u8; 32], mut ip: Ipv4Addr, s: Status) {
    thread::spawn(move || loop {
        let connect = |ip: Ipv4Addr| -> Result<()> {
            let addr = SocketAddr::from((ip, PORT));
            if !lan(addr) {
                return Err("Только локальная сеть".into());
            }
            let socket = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
            sync(socket, &secret, true, &store, &s)
        };
        if connect(ip).is_err() {
            status(&s, "Нет связи · повтор автоматически");
            if let Some(other) = find() {
                if other != ip && connect(other).is_ok() {
                    ip = other;
                }
            }
        }
        thread::sleep(Duration::from_secs(3));
    });
}
