//! home-on-card: home directories that survive power-off on network boot
//! (issue #1320).
//!
//! The root filesystem of a network-boot image is in RAM, so files in /home
//! are gone at power-off. At boot, before the login and the desktop, this
//! tool mounts the SD card's data partition at /scheme/data, and replaces
//! every /home/<name> by a link to /scheme/data/home/<name>. On the first
//! boot it copies the image's home directory there.
//!
//! It also adds the scheme `data` to the schemes that ordinary users may
//! open (/etc/login_schemes.toml, which is in RAM, so this is done at every
//! boot): without it only root could follow the link.
//!
//! Whatever goes wrong (no card, no data partition, a mount that hangs, a
//! card that cannot be written), the home directories stay in RAM, one line
//! says so, and the exit status is 0: the login must always come.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::{chown, symlink, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

const DISK: &str = "/scheme/disk.mmc/0p1";
const DATA: &str = "/scheme/data";
const SCHEMES: &str = "/etc/login_schemes.toml";
/// A mount takes well under a second; a card that does not answer must not
/// keep the login away.
const MOUNT_LIMIT: Duration = Duration::from_secs(20);

#[derive(Debug, PartialEq)]
struct User {
    name: String,
    uid: u32,
    gid: u32,
    home: PathBuf,
}

fn err(text: impl Into<String>) -> io::Error {
    io::Error::other(text.into())
}

/// The users whose home directory is directly in /home. Redox separates the
/// fields of /etc/passwd with semicolons: name;uid;gid;full name;home;shell.
fn users(passwd: &str) -> Vec<User> {
    passwd
        .lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split(';').collect();
            let home = PathBuf::from(f.get(4)?);
            if home.parent() != Some(Path::new("/home")) {
                return None;
            }
            Some(User {
                name: f[0].to_string(),
                uid: f[1].parse().ok()?,
                gid: f[2].parse().ok()?,
                home,
            })
        })
        .collect()
}

/// Adds "data" to every user's scheme list that has neither it nor "*".
fn allow_data(config: &str) -> String {
    let mut out = String::new();
    let mut rest = config;
    while let Some(start) = rest.find("schemes = [") {
        let list = start + "schemes = [".len();
        let Some(len) = rest[list..].find(']') else { break };
        let body: String = rest[list..list + len]
            .lines()
            .map(|l| l.split('#').next().unwrap_or(""))
            .collect();
        out.push_str(&rest[..list]);
        if !body.contains("\"*\"") && !body.contains("\"data\"") {
            out.push_str(if body.trim().is_empty() { "\"data\"" } else { "\"data\", " });
        }
        out.push_str(&rest[list..list + len + 1]);
        rest = &rest[list + len + 1..];
    }
    out.push_str(rest);
    out
}

/// Mounts the data partition, unless it is mounted already.
fn mount() -> io::Result<()> {
    if Path::new(DATA).is_dir() {
        return Ok(());
    }
    if fs::metadata(DISK).is_err() {
        return Err(err("no SD card with a data partition"));
    }
    let mut child = Command::new("redoxfs").args(["--if-redoxfs", DISK, "data"]).spawn()?;
    let start = Instant::now();
    // redoxfs goes into the background once the filesystem is mounted.
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() > MOUNT_LIMIT {
            let _ = child.kill();
            return Err(err(format!("the SD card did not mount within {} s", MOUNT_LIMIT.as_secs())));
        }
        sleep(Duration::from_millis(20));
    };
    if !status.success() {
        return Err(err(format!("the SD card's data partition does not mount ({status})")));
    }
    if !Path::new(DATA).is_dir() {
        return Err(err("the SD card has no data partition for Redox"));
    }
    Ok(())
}

/// Writes a small file, reads it back and removes it.
fn check_writable(data: &Path) -> io::Result<()> {
    let path = data.join(".home-on-card");
    let text = b"home-on-card\n";
    let mut file = File::create(&path)?;
    file.write_all(text)?;
    file.sync_all()?;
    drop(file);
    let mut back = Vec::new();
    File::open(&path)?.read_to_end(&mut back)?;
    fs::remove_file(&path)?;
    if back == text { Ok(()) } else { Err(err("read back something else")) }
}

/// Copies a directory tree; everything belongs to the user afterwards.
fn copy_tree(from: &Path, to: &Path, uid: u32, gid: u32) -> io::Result<()> {
    let meta = fs::symlink_metadata(from)?;
    if meta.file_type().is_symlink() {
        return symlink(fs::read_link(from)?, to);
    }
    if meta.is_dir() {
        fs::create_dir(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy_tree(&entry.path(), &to.join(entry.file_name()), uid, gid)?;
        }
    } else {
        fs::copy(from, to)?;
        File::open(to)?.sync_all()?;
    }
    fs::set_permissions(to, fs::Permissions::from_mode(meta.mode() & 0o7777))?;
    chown(to, Some(uid), Some(gid))
}

/// Moves one home directory to the card: `<root>/home/<name>` becomes a link
/// to `<data>/home/<name>`. A copy that a power cut interrupts is under a
/// temporary name and starts again at the next boot.
fn link_home(root: &Path, data: &Path, user: &User) -> io::Result<()> {
    let image = root.join(user.home.strip_prefix("/").unwrap());
    let homes = data.join("home");
    let card = homes.join(image.file_name().unwrap());
    if fs::read_link(&image).is_ok_and(|target| target == card) {
        return Ok(());
    }
    fs::create_dir_all(&homes)?;
    if fs::symlink_metadata(&card).is_err() {
        let new = homes.join(format!(".new-{}", user.name));
        if fs::symlink_metadata(&new).is_ok() {
            fs::remove_dir_all(&new)?;
        }
        if image.is_dir() {
            copy_tree(&image, &new, user.uid, user.gid)?;
        } else {
            fs::create_dir(&new)?;
            fs::set_permissions(&new, fs::Permissions::from_mode(0o700))?;
            chown(&new, Some(user.uid), Some(user.gid))?;
        }
        fs::rename(&new, &card)?;
    }
    if !card.is_dir() {
        return Err(err(format!("{} is not a directory", card.display())));
    }
    let old = image.with_file_name(format!(".image-{}", user.name));
    let had_image = fs::symlink_metadata(&image).is_ok();
    if had_image {
        fs::rename(&image, &old)?;
    }
    if let Err(e) = symlink(&card, &image) {
        if had_image {
            fs::rename(&old, &image)?;
        }
        return Err(e);
    }
    Ok(())
}

fn run() -> io::Result<Vec<String>> {
    let start = Instant::now();
    mount()?;
    let data = Path::new(DATA);
    check_writable(data).map_err(|e| err(format!("the SD card cannot be written ({e})")))?;
    let config = fs::read_to_string(SCHEMES)?;
    let allowed = allow_data(&config);
    if allowed != config {
        fs::write(SCHEMES, allowed)?;
    }
    let mut done = Vec::new();
    for user in users(&fs::read_to_string("/etc/passwd")?) {
        match link_home(Path::new("/"), data, &user) {
            Ok(()) => done.push(user.name),
            Err(e) => println!(
                "home-on-card: {} stays in memory, its files are lost at power-off: {e}",
                user.home.display()
            ),
        }
    }
    println!(
        "home-on-card: home directories on the SD card: {} ({} ms)",
        done.join(", "),
        start.elapsed().as_millis()
    );
    Ok(done)
}

fn main() {
    if let Err(e) = run() {
        println!("home-on-card: {e}; files in /home are in memory and lost at power-off");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tempdir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("home-on-card-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("root/home/user/.config")).unwrap();
        fs::create_dir_all(dir.join("data")).unwrap();
        fs::write(dir.join("root/home/user/.config/a"), "image").unwrap();
        dir
    }

    fn me(dir: &Path) -> User {
        let m = fs::metadata(dir).unwrap();
        User { name: "user".into(), uid: m.uid(), gid: m.gid(), home: "/home/user".into() }
    }

    #[test]
    fn only_users_in_home() {
        let list = users("root;0;0;root;/root;/usr/bin/ion\nuser;1000;1000;user;/home/user;/usr/bin/ion\nbad\n");
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].name.as_str(), list[0].uid), ("user", 1000));
    }

    #[test]
    fn data_is_added_once_and_not_for_root() {
        let config = "[user_schemes.root]\nschemes = [\"*\"]\n[user_schemes.user]\nschemes = [\n  # no \"data\" here\n  \"file\",\n]\n";
        let new = allow_data(config);
        assert!(new.contains("schemes = [\"*\"]"));
        assert_eq!(new.matches("\"data\",").count(), 1);
        assert_eq!(allow_data(&new), new);
        assert_eq!(allow_data("schemes = []"), "schemes = [\"data\"]");
        assert_eq!(allow_data("schemes = [\"file\""), "schemes = [\"file\"");
    }

    #[test]
    fn first_boot_copies_and_the_next_keeps_changes() {
        let dir = tempdir("keep");
        let (root, data, user) = (dir.join("root"), dir.join("data"), me(&dir));
        link_home(&root, &data, &user).unwrap();
        assert_eq!(fs::read_to_string(root.join("home/user/.config/a")).unwrap(), "image");
        fs::write(root.join("home/user/.config/a"), "mine").unwrap();
        link_home(&root, &data, &user).unwrap();
        // The next boot starts with a fresh root.
        fs::remove_dir_all(&root).unwrap();
        fs::create_dir_all(root.join("home/user/.config")).unwrap();
        fs::write(root.join("home/user/.config/a"), "new image").unwrap();
        link_home(&root, &data, &user).unwrap();
        assert_eq!(fs::read_to_string(root.join("home/user/.config/a")).unwrap(), "mine");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_interrupted_copy_starts_again() {
        let dir = tempdir("cut");
        let (root, data, user) = (dir.join("root"), dir.join("data"), me(&dir));
        fs::create_dir_all(data.join("home/.new-user")).unwrap();
        link_home(&root, &data, &user).unwrap();
        assert_eq!(fs::read_to_string(root.join("home/user/.config/a")).unwrap(), "image");
        assert!(!data.join("home/.new-user").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_in_the_way_keeps_the_home_in_ram() {
        let dir = tempdir("file");
        let (root, data, user) = (dir.join("root"), dir.join("data"), me(&dir));
        fs::create_dir_all(data.join("home")).unwrap();
        fs::write(data.join("home/user"), "no directory").unwrap();
        assert!(link_home(&root, &data, &user).is_err());
        assert_eq!(fs::read_to_string(root.join("home/user/.config/a")).unwrap(), "image");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn writable_check_leaves_nothing() {
        let dir = tempdir("write");
        check_writable(&dir.join("data")).unwrap();
        assert_eq!(fs::read_dir(dir.join("data")).unwrap().count(), 0);
        fs::remove_dir_all(dir).unwrap();
    }
}
