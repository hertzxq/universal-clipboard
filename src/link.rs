use crate::store::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use std::{
    fs::{self, File},
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket},
    sync::{mpsc, Arc, Mutex},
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
    exchange(Channel::open(socket, secret, client)?, client, store, s)
}

fn exchange(mut ch: Channel, client: bool, store: &Store, s: &Status) -> Result<()> {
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
// A key and its history always travel together, even when two LANs use the same IP.
pub struct Target {
    pub slot: usize,
    pub store: Store,
    pub status: Status,
    pub key: [u8; 32],
    pub ip: Ipv4Addr,
}

#[derive(Default)]
struct Connection {
    revision: u64,
    socket: Option<TcpStream>,
}

impl Connection {
    fn cancel(&mut self) {
        self.revision += 1;
        if let Some(socket) = self.socket.take() {
            let _ = socket.shutdown(std::net::Shutdown::Both);
        }
    }
}

struct Plan {
    revision: u64,
    targets: Vec<Target>,
    selected: mpsc::Sender<usize>,
    last: Option<usize>,
}

pub struct Client {
    plans: mpsc::Sender<Plan>,
    connection: Arc<Mutex<Connection>>,
    selected: mpsc::Receiver<usize>,
}

impl Client {
    pub fn new() -> Self {
        let (plans, rx) = mpsc::channel::<Plan>();
        let connection = Arc::new(Mutex::new(Connection::default()));
        let state = connection.clone();
        thread::spawn(move || {
            let Ok(mut plan) = rx.recv() else {
                return;
            };
            loop {
                while let Ok(next) = rx.try_recv() {
                    plan = next;
                }
                if !plan.targets.is_empty() {
                    plan.poll(&state, PORT, find);
                }
                match rx.recv_timeout(Duration::from_secs(3)) {
                    Ok(next) => plan = next,
                    Err(mpsc::RecvTimeoutError::Timeout) => (),
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
        });
        Self {
            plans,
            connection,
            selected: mpsc::channel().1,
        }
    }

    pub fn configure(&mut self, targets: Vec<Target>) {
        let mut conn = self.connection.lock().unwrap();
        conn.cancel();
        let (selected, rx) = mpsc::channel();
        self.selected = rx;
        let _ = self.plans.send(Plan {
            revision: conn.revision,
            targets,
            selected,
            last: None,
        });
    }

    pub fn detected(&self) -> Option<usize> {
        self.selected.try_iter().last()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.connection.lock().unwrap().cancel();
    }
}

impl Plan {
    fn poll(
        &mut self,
        state: &Mutex<Connection>,
        port: u16,
        discover: impl FnOnce() -> Option<Ipv4Addr>,
    ) {
        for i in 0..self.targets.len() {
            let ip = self.targets[i].ip;
            if self.attempt(i, ip, port, state) {
                return;
            }
        }
        if let Some(ip) = discover() {
            for i in 0..self.targets.len() {
                if self.targets[i].ip != ip && self.attempt(i, ip, port, state) {
                    return;
                }
            }
        }
    }

    fn attempt(
        &mut self,
        index: usize,
        ip: Ipv4Addr,
        port: u16,
        state: &Mutex<Connection>,
    ) -> bool {
        let target = &mut self.targets[index];
        let addr = SocketAddr::from((ip, port));
        if !lan(addr) {
            return false;
        }
        if state.lock().unwrap().revision != self.revision {
            return true;
        }
        let try_open = || -> Result<Channel> {
            let socket = TcpStream::connect_timeout(&addr, Duration::from_millis(1200))?;
            {
                let mut conn = state.lock().unwrap();
                if conn.revision != self.revision {
                    return Err("Привязка изменена".into());
                }
                conn.socket = Some(socket.try_clone()?);
            }
            Channel::open(socket, &target.key, true)
        };
        let Ok(channel) = try_open() else {
            let mut conn = state.lock().unwrap();
            conn.socket = None;
            if conn.revision == self.revision {
                status(&target.status, "Нет связи · повтор автоматически");
            }
            return false;
        };
        // Only a completed Noise handshake can select a history. Notify BEFORE copying large files.
        if self.last != Some(target.slot) {
            if self.selected.send(target.slot).is_err() {
                return true;
            }
            self.last = Some(target.slot);
        }
        target.ip = ip;
        if exchange(channel, true, &target.store, &target.status).is_err() {
            status(&target.status, "Соединение прервано");
        }
        state.lock().unwrap().socket = None;
        self.targets.swap(0, index);
        true
    }
}

#[cfg(test)]
mod roaming {
    use super::*;
    use crate::devices::waiting;

    // Run a single reachable Windows host at a time. Both networks have exactly the same IP.
    fn visit(plan: &mut Plan, pc: Store, key: [u8; 32], attempts: usize) -> Result<()> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        let server = thread::spawn(move || -> Result<bool> {
            for _ in 0..attempts {
                if sync(listener.accept()?.0, &key, false, &pc, &waiting()).is_ok() {
                    return Ok(true);
                }
            }
            Ok(false)
        });
        plan.poll(&Mutex::new(Connection::default()), port, || None);
        assert!(server.join().unwrap()?);
        Ok(())
    }

    #[test]
    fn roam_home_office_home_at_same_ip() -> Result<()> {
        let root = tempfile::tempdir()?;
        let open = |name: &str| Store::open(root.path().join(name));
        let home = open("home")?;
        let office = open("office")?;
        let mac_home = open("mac-home")?;
        let mac_office = open("mac-office")?;
        let personal = random();
        let work = random();
        let target = |slot, store, key| Target {
            slot,
            store,
            key,
            status: waiting(),
            ip: Ipv4Addr::LOCALHOST,
        };
        let (selected, rx) = mpsc::channel();
        let mut plan = Plan {
            revision: 0,
            targets: vec![
                target(0, mac_home.clone(), personal),
                target(1, mac_office.clone(), work),
            ],
            selected,
            last: None,
        };
        mac_home.add_text("private")?;
        office.add_text("business")?;
        visit(&mut plan, home.clone(), personal, 1)?;
        assert_eq!(rx.try_recv()?, 0);
        let personal_id = home.list()?[0].id.clone();
        visit(&mut plan, office.clone(), work, 2)?;
        assert_eq!(rx.try_recv()?, 1);
        assert_eq!(office.list()?.len(), 1);
        assert!(!mac_office.data(&personal_id).exists());
        let work_id = mac_office.list()?[0].id.clone();
        mac_office.delete(&work_id)?;
        mac_office.add_text("office offline")?;
        mac_home.add_text("home offline")?;
        visit(&mut plan, home.clone(), personal, 2)?;
        assert_eq!(rx.try_recv()?, 0);
        assert!(!home.removed(&work_id));
        assert_eq!(home.list()?.len(), 2);
        assert!(home
            .list()?
            .iter()
            .all(|item| item.text == Some("private".into())
                || item.text == Some("home offline".into())));
        visit(&mut plan, office.clone(), work, 2)?;
        assert_eq!(rx.try_recv()?, 1);
        assert!(office.removed(&work_id));
        assert_eq!(office.list()?.len(), 1);
        assert_eq!(office.list()?[0].text.as_deref(), Some("office offline"));
        assert!(!office.data(&personal_id).exists());
        Ok(())
    }
}
