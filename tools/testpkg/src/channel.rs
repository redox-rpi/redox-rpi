//! `channel.toml`, next to the repository of one pull request: which image
//! the packages were built for, and what to install and start.

use std::collections::BTreeMap;

use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Channel {
    /// The pull request, or `main`.
    pub name: String,
    /// The commit the packages were built from.
    pub commit: String,
    /// `BUILD_ID` of the image the packages were built for.
    pub image: String,
    /// The packages to install, or to update when the image has them.
    pub packages: Vec<String>,
    /// Service files to start afterwards, in this order.
    #[serde(default)]
    pub services: Vec<String>,
    /// Repository with the packages of the image itself. Only needed when the
    /// channel replaces a package that the image already has.
    pub back: Option<String>,
}

impl Channel {
    pub fn parse(text: &str) -> Result<Self, String> {
        let channel: Self = toml::from_str(text).map_err(|err| format!("channel.toml: {err}"))?;
        if channel.packages.is_empty() {
            return Err("channel.toml: no packages".into());
        }
        Ok(channel)
    }

    /// Refuses an image the packages were not built for: a package can need a
    /// kernel, relibc or base that this image does not have.
    pub fn check_image(&self, release: &str) -> Result<(), String> {
        let build =
            build_id(release).ok_or("this image has no BUILD_ID in /etc/redox-rpi-release")?;
        if build == self.image {
            return Ok(());
        }
        Err(format!("{} was built for image {}, this is {build}", self.name, self.image))
    }
}

fn build_id(release: &str) -> Option<&str> {
    let value = release.lines().find_map(|line| line.strip_prefix("BUILD_ID="))?;
    Some(value.trim().trim_matches('"')).filter(|id| !id.is_empty())
}

/// The index of a repository (`repo.toml`): package name to hash.
pub fn parse_index(text: &str) -> Result<BTreeMap<String, String>, String> {
    #[derive(Deserialize)]
    struct Index {
        packages: BTreeMap<String, String>,
    }
    toml::from_str::<Index>(text)
        .map(|index| index.packages)
        .map_err(|err| format!("repo.toml: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHANNEL: &str = r#"
        name = "1323"
        commit = "0123abc"
        image = "v0.11.0-dev-1-gabc"
        packages = ["bluetooth", "bt"]
        services = ["51_btd.service"]
    "#;

    #[test]
    fn reads_a_channel() {
        let channel = Channel::parse(CHANNEL).unwrap();
        assert_eq!(channel.packages, ["bluetooth", "bt"]);
        assert_eq!(channel.back, None);
    }

    #[test]
    fn refuses_a_channel_without_packages_or_with_an_unknown_key() {
        assert!(Channel::parse(&CHANNEL.replace(r#""bluetooth", "bt""#, "")).is_err());
        assert!(Channel::parse(&format!("{CHANNEL}\nbakc = \"x\"")).is_err());
    }

    #[test]
    fn accepts_only_the_image_it_was_built_for() {
        let channel = Channel::parse(CHANNEL).unwrap();
        assert!(channel.check_image("NAME=\"x\"\nBUILD_ID=\"v0.11.0-dev-1-gabc\"\n").is_ok());
        let err = channel.check_image("BUILD_ID=\"v0.10.0\"\n").unwrap_err();
        assert!(err.contains("this is v0.10.0"), "{err}");
        assert!(channel.check_image("NAME=\"x\"\n").is_err());
    }

    #[test]
    fn reads_an_index() {
        let index = parse_index("build_id = \"b\"\n[packages]\nbt = \"12\"\n").unwrap();
        assert_eq!(index["bt"], "12");
    }
}
