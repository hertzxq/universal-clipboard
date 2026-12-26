use super::*;
use std::net::{TcpListener, TcpStream};
struct Nodes(Store, Store, PathBuf);
impl Nodes {
    fn new() -> Self {
        let root = env::temp_dir().join(format!("perekin-{}", link::new_code()));
        Self(
            Store::open(root.join("pc")).unwrap(),
            Store::open(root.join("mac")).unwrap(),
            root,
        )
    }
    fn exchange(&self, a: [u8; 32], b: [u8; 32]) -> (bool, bool) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let pc = self.0.clone();
        let status = || Arc::new(Mutex::new((String::new(), Instant::now())));
        let server = thread::spawn(move || {
            link::sync(listener.accept().unwrap().0, &a, false, &pc, &status()).is_ok()
        });
        let client = link::sync(
            TcpStream::connect(addr).unwrap(),
            &b,
            true,
            &self.1,
            &status(),
        )
        .is_ok();
        (server.join().unwrap(), client)
    }
}
impl Drop for Nodes {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.2);
    }
}
#[test]
fn sleep_restart_catch_up_both_directions() -> Result<()> {
    let pair = Nodes::new();
    let pc = load(&pair.0, false)?.unwrap();
    let mac = Pair {
        code: pc.code.clone(),
        host: Some(Ipv4Addr::LOCALHOST),
    };
    persist(&pair.1, &mac)?;
    let k = link::key(&pc.code)?;
    assert_eq!(pair.exchange(k, k), (true, true));
    pair.0.add_text("Сообщение с ПК")?;
    let name = "Видео.mp4";
    let path = pair.2.join(name);
    let data = vec![42u8; 8 * 1024 * 1024 + 15];
    fs::write(&path, &data)?;
    pair.1.import(&path)?;
    fs::remove_file(path)?;
    let pc = load(&pair.0, false)?.unwrap();
    let mac = load(&pair.1, true)?.unwrap();
    assert_eq!(
        pair.exchange(link::key(&pc.code)?, link::key(&mac.code)?),
        (true, true)
    );
    assert_eq!(pair.exchange(k, k), (true, true));
    for s in [&pair.0, &pair.1] {
        let items = s.list()?;
        assert_eq!(items.len(), 2);
        for item in items {
            let bytes = fs::read(s.data(&item.id))?;
            if item.name == name {
                assert_eq!(bytes, data)
            } else {
                assert_eq!(bytes, "Сообщение с ПК".as_bytes())
            }
        }
    }
    let id = pair.0.list()?[0].id.clone();
    pair.0.delete(&id)?;
    assert_eq!(pair.exchange(k, k), (true, true));
    assert!(pair.1.removed(&id));
    assert!(!pair.1.data(&id).exists());
    assert_eq!(pair.0.list()?.len(), 1);
    Ok(())
}
#[test]
fn wrong_code_does_not_sync() -> Result<()> {
    let pair = Nodes::new();
    pair.0.add_text("local")?;
    assert_eq!(pair.exchange(random(), random()), (false, false));
    assert!(pair.1.list()?.is_empty());
    Ok(())
}
#[test]
fn interrupted_file_is_not_published() -> Result<()> {
    let pair = Nodes::new();
    assert!(pair.0.add("x".into(), None, 999, |_| Ok(())).is_err());
    assert!(pair.0.list()?.is_empty());
    assert!(!valid("../bad"));
    Ok(())
}
