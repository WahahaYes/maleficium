//! The endpoint of a data dir: who gets to host it, and what a connection
//! carries. The socket is in the user's real folder, under the name of a data
//! dir only this process has.

use std::path::{Path, PathBuf};

use mfw_project::Dirs;
use mfw_project::endpoint::{self, Bound, Endpoint, Listener, Stream};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// How long a first line may be here.
const LONGEST: u64 = 1 << 15;

/// A data dir of this process. Dropping it deletes what it left behind.
struct Case {
    root: PathBuf,
    endpoint: Endpoint,
}

impl Case {
    fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("endpoint-{}-{name}", std::process::id()));
        let endpoint = endpoint::path(&Dirs::under(&root)).unwrap();
        Self { root, endpoint }
    }

    async fn host(&self) -> Listener {
        match endpoint::bind(&self.endpoint).await.unwrap() {
            Bound::Host(listener) => listener,
            Bound::Taken => panic!("{} is taken", self.endpoint),
        }
    }

    async fn is_taken(&self) -> bool {
        matches!(endpoint::bind(&self.endpoint).await, Ok(Bound::Taken))
    }

    /// A client and the host's end of its connection.
    async fn pair(&self, listener: &mut Listener) -> (Stream, Stream) {
        let client = endpoint::connect(&self.endpoint).await.unwrap();
        (client, listener.accept().await.unwrap())
    }

    #[cfg(unix)]
    fn file(&self, extension: &str) -> PathBuf {
        Path::new(&self.endpoint.to_string()).with_extension(extension)
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
        #[cfg(unix)]
        let _ = std::fs::remove_file(self.file("lock"));
    }
}

#[tokio::test]
async fn one_process_hosts_a_data_dir_until_it_lets_go() {
    let (one, two) = (Case::new("one"), Case::new("two"));
    assert!(!one.root.exists());
    assert!(endpoint::connect(&one.endpoint).await.is_err());

    let host = one.host().await;
    assert!(one.is_taken().await);
    let _other = two.host().await;
    // A client the host has not accepted yet changes nothing.
    let _waiting = endpoint::connect(&two.endpoint).await.unwrap();
    assert!(two.is_taken().await);

    // The name does not change once the data dir is there.
    std::fs::create_dir_all(&one.root).unwrap();
    let again = endpoint::path(&Dirs::under(&one.root)).unwrap();
    assert_eq!(again, one.endpoint);

    drop(host);
    assert!(endpoint::connect(&one.endpoint).await.is_err());
    one.host().await;
}

#[tokio::test]
async fn a_second_client_connects_while_the_first_is_open() {
    let case = Case::new("clients");
    let mut host = case.host().await;
    let mut pairs = [case.pair(&mut host).await, case.pair(&mut host).await];
    for (i, (client, served)) in (0u8..).zip(&mut pairs) {
        client.write_all(&[i]).await.unwrap();
        assert_eq!(served.read_u8().await.unwrap(), i);
        served.write_all(&[i + 10]).await.unwrap();
        assert_eq!(client.read_u8().await.unwrap(), i + 10);
    }
}

#[tokio::test]
async fn a_client_is_served_after_a_launch_that_lost() {
    let case = Case::new("lost");
    let mut host = case.host().await;
    let serve = async {
        loop {
            // On Windows the launch that lost connects too, and says nothing.
            let served = host.accept().await.unwrap();
            if let Ok((line, mut served)) = endpoint::read_first_line(served, LONGEST).await {
                served.write_all(line.as_bytes()).await.unwrap();
                return served;
            }
        }
    };
    let launches = async {
        assert!(case.is_taken().await);
        let mut client = endpoint::connect(&case.endpoint).await.unwrap();
        client.write_all(b"HELLO\n").await.unwrap();
        let mut reply = [0; 5];
        client.read_exact(&mut reply).await.unwrap();
        assert_eq!(&reply, b"HELLO");
    };
    tokio::join!(serve, launches);
}

#[tokio::test]
async fn the_first_line_is_read_and_then_read_again() {
    let case = Case::new("lines");
    let mut host = case.host().await;
    // The second first line is longer than a reader's buffer.
    for first in [
        r#"{"id":1}"#.to_owned(),
        format!(r#"{{"é":"{}"}}"#, "x".repeat(20_000)),
    ] {
        let (mut client, served) = case.pair(&mut host).await;
        let sent = format!("{first}\n{{\"id\":2}}\n{{\"id\":3}}\n");
        // Read while it is written: the system holds only part of it.
        let read = async {
            let (line, mut served) = endpoint::read_first_line(served, LONGEST).await.unwrap();
            assert_eq!(line, first);
            let mut got = vec![0; sent.len()];
            served.read_exact(&mut got).await.unwrap();
            assert!(got == sent.as_bytes());
            served
        };
        let (written, mut served) = tokio::join!(client.write_all(sent.as_bytes()), read);
        written.unwrap();
        // Both ways stay open.
        served.write_all(b"ok").await.unwrap();
        let mut reply = [0; 2];
        client.read_exact(&mut reply).await.unwrap();
        assert_eq!(&reply, b"ok");
    }

    // A line cut short is not a line.
    let (mut client, served) = case.pair(&mut host).await;
    client.write_all(b"SHOW").await.unwrap();
    client.flush().await.unwrap();
    drop(client);
    assert!(endpoint::read_first_line(served, LONGEST).await.is_err());

    // Nor is one that is too long, whose client still writes.
    let (mut client, served) = case.pair(&mut host).await;
    let endless = [b'x'; LONGEST as usize + 1];
    let read = endpoint::read_first_line(served, LONGEST);
    let (_, read) = tokio::join!(client.write_all(&endless), read);
    assert!(read.is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn only_the_lock_holder_replaces_a_stale_socket() {
    use std::os::unix::fs::MetadataExt;
    use std::time::SystemTime;

    let case = Case::new("stale");
    drop(case.host().await);
    let (socket, lock) = (case.file("sock"), case.file("lock"));
    assert!(!socket.exists());

    drop(std::os::unix::net::UnixListener::bind(&socket).unwrap());
    let stale = std::fs::metadata(&socket).unwrap().ino();
    let holder = std::fs::File::options().write(true).open(&lock).unwrap();
    holder.lock().unwrap();
    assert!(case.is_taken().await);
    assert_eq!(std::fs::metadata(&socket).unwrap().ino(), stale);

    holder.set_modified(SystemTime::UNIX_EPOCH).unwrap();
    drop(holder);
    let mut host = case.host().await;
    case.pair(&mut host).await;

    // Taking the lock and touching both say they are in use.
    let age = |path: &Path| std::fs::metadata(path).unwrap().modified().unwrap();
    assert!(age(&lock) > SystemTime::UNIX_EPOCH);

    // With its files deleted the host is replaced, and leaves the next one's
    // files alone.
    host.touch().unwrap();
    std::fs::remove_file(&socket).unwrap();
    std::fs::remove_file(&lock).unwrap();
    let mut next = case.host().await;
    assert!(host.touch().is_err());
    drop(host);
    next.touch().unwrap();
    case.pair(&mut next).await;
}
