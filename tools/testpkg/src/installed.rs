//! What is installed, from the list `pkg` keeps, and what changed since.

use std::collections::BTreeMap;

use serde::Deserialize;

pub const LIST: &str = "/etc/pkg/packages.toml";

/// Package name to hash.
pub type Packages = BTreeMap<String, String>;

pub fn read() -> Result<Packages, String> {
    parse(&text()?)
}

fn text() -> Result<String, String> {
    std::fs::read_to_string(LIST).map_err(|err| format!("{LIST}: {err}"))
}

#[derive(Deserialize)]
struct Key {
    pkey: String,
}

/// The key `pkg` remembers for packages from this host.
pub fn known_key(host: &str) -> Result<Option<String>, String> {
    find_key(&text()?, host)
}

fn find_key(list: &str, host: &str) -> Result<Option<String>, String> {
    #[derive(Deserialize)]
    struct List {
        #[serde(default)]
        pubkeys: BTreeMap<String, Key>,
    }
    let mut list: List = toml::from_str(list).map_err(|err| format!("{LIST}: {err}"))?;
    Ok(list.pubkeys.remove(host).map(|key| key.pkey))
}

/// The key in a repository's `id_ed25519.pub.toml`.
pub fn parse_key(text: &str) -> Result<String, String> {
    toml::from_str::<Key>(text).map(|key| key.pkey).map_err(|err| format!("public key: {err}"))
}

fn parse(text: &str) -> Result<Packages, String> {
    #[derive(Deserialize)]
    struct List {
        #[serde(default)]
        installed: BTreeMap<String, Entry>,
    }
    #[derive(Deserialize)]
    struct Entry {
        blake3: String,
    }
    let list: List = toml::from_str(text).map_err(|err| format!("{LIST}: {err}"))?;
    Ok(list.installed.into_iter().map(|(name, entry)| (name, entry.blake3)).collect())
}

/// How the installed packages differ from an earlier state.
#[derive(Debug, Default, PartialEq)]
pub struct Changes {
    pub added: Vec<String>,
    pub replaced: Vec<String>,
    pub missing: Vec<String>,
}

pub fn changes(before: &Packages, now: &Packages) -> Changes {
    let names = |from: &Packages, keep: &dyn Fn(&str, &str) -> bool| {
        from.iter().filter(|(name, hash)| keep(name, hash)).map(|(name, _)| name.clone()).collect()
    };
    Changes {
        added: names(now, &|name, _| !before.contains_key(name)),
        replaced: names(now, &|name, hash| before.get(name).is_some_and(|old| old != hash)),
        missing: names(before, &|name, _| !now.contains_key(name)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(list: &[(&str, &str)]) -> Packages {
        list.iter().map(|(name, hash)| (name.to_string(), hash.to_string())).collect()
    }

    #[test]
    fn reads_the_list_of_pkg() {
        let text = "protected = [\"base\"]\n[pubkeys.local]\npkey = \"7c\"\n\
                    [installed.bt]\nremote = \"local\"\nblake3 = \"12\"\nmanual = true\n";
        assert_eq!(parse(text).unwrap(), set(&[("bt", "12")]));
        assert_eq!(parse("").unwrap(), set(&[]));
    }

    #[test]
    fn finds_the_key_of_a_host() {
        let list = "[pubkeys.local]\npkey = \"7c\"\n[pubkeys.\"192.0.2.1\"]\npkey = \"ea\"\n";
        assert_eq!(find_key(list, "192.0.2.1").unwrap().as_deref(), Some("ea"));
        assert_eq!(find_key(list, "host").unwrap(), None);
        assert_eq!(parse_key("pkey = \"ea\"\n").unwrap(), "ea");
    }

    #[test]
    fn finds_what_changed() {
        let before = set(&[("a", "1"), ("b", "1"), ("c", "1")]);
        let now = set(&[("a", "1"), ("b", "2"), ("d", "1")]);
        let found = changes(&before, &now);
        assert_eq!(found.added, ["d"]);
        assert_eq!(found.replaced, ["b"]);
        assert_eq!(found.missing, ["c"]);
        assert_eq!(changes(&before, &before), Changes::default());
    }
}
