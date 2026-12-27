//! A release as GitHub describes it, and which releases are offered.

use semver::Version;
use serde::Deserialize;

use super::source::{Failure, Reason};

/// Every address the update opens or downloads starts with this.
pub const REPOSITORY: &str = "https://github.com/kosbrown/terrane/";

/// One release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    /// The release page (under [`REPOSITORY`]).
    pub page: String,
    pub assets: Vec<Asset>,
}

/// One file of a release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    /// The download address (under [`REPOSITORY`]).
    pub url: String,
    pub size: u64,
}

/// The parts of GitHub's answer that are read.
#[derive(Deserialize)]
struct Answer {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<AnswerAsset>,
}

#[derive(Deserialize)]
struct AnswerAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

impl Release {
    /// Read GitHub's answer. An address outside the repository is an error for the page, and
    /// leaves a file out.
    pub fn parse(json: &[u8]) -> Result<Release, Failure> {
        let bad = || Reason::GitHub.because("the answer cannot be read");
        let a: Answer = serde_json::from_slice(json).map_err(|_| bad())?;
        let tag = a.tag_name.strip_prefix('v').unwrap_or(&a.tag_name);
        let version = Version::parse(tag).map_err(|_| bad())?;
        if a.draft || a.prerelease || !is_ours(&a.html_url) {
            return Err(bad());
        }
        let assets = a
            .assets
            .into_iter()
            .filter(|f| is_ours(&f.browser_download_url))
            .map(|f| Asset {
                name: f.name,
                url: f.browser_download_url,
                size: f.size,
            })
            .collect();
        Ok(Release {
            version,
            page: a.html_url,
            assets,
        })
    }

    /// Whether this release is offered to a user of `current`: a newer final version, never an
    /// older or equal one.
    pub fn is_newer_than(&self, current: &Version) -> bool {
        self.version.pre.is_empty() && self.version.cmp_precedence(current).is_gt()
    }

    /// The file `name` of the release.
    pub fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|a| a.name == name)
    }

    /// The package for this computer, by its name without `.tar.gz`: `terrane-1.1.0-linux-x86_64`.
    pub fn package_name(&self) -> String {
        format!("terrane-{}-linux-{}", self.version, std::env::consts::ARCH)
    }

    /// The AppImage for this computer: `Terrane-1.1.0-x86_64.AppImage`.
    pub fn app_image_name(&self) -> String {
        format!(
            "Terrane-{}-{}.AppImage",
            self.version,
            std::env::consts::ARCH
        )
    }
}

/// Whether `url` is an address of the project's public repository, written plainly: no `..`, no
/// user name, no query, no escape that another program could read differently.
pub fn is_ours(url: &str) -> bool {
    url.strip_prefix(REPOSITORY).is_some_and(|rest| {
        !rest.contains("..")
            && rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/._-+~".contains(&b))
    })
}

/// The SHA-256 of `name` in the text of a `.sha256` file (`<64 hex digits>  <name>`).
pub fn parse_checksum(text: &str, name: &str) -> Option<[u8; 32]> {
    let mut words = text.split_whitespace();
    let (hex, file) = (words.next()?, words.next()?);
    if words.next().is_some() || file.trim_start_matches('*') != name || hex.len() != 64 {
        return None;
    }
    let mut sum = [0u8; 32];
    for (byte, pair) in sum.iter_mut().zip(hex.as_bytes().chunks(2)) {
        let digit = |b: u8| char::from(b).to_digit(16);
        *byte = (digit(pair[0])? * 16 + digit(pair[1])?) as u8;
    }
    Some(sum)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::testing::answer;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn only_a_newer_final_version_is_offered() {
        let newer = |new: &str, old: &str| {
            Release {
                version: v(new),
                page: String::new(),
                assets: Vec::new(),
            }
            .is_newer_than(&v(old))
        };
        assert!(newer("1.0.1", "1.0.0"));
        assert!(newer("1.10.0", "1.9.0"), "by number, not by text");
        assert!(newer("1.1.0", "1.1.0-rc.1"));
        assert!(newer("2.0.0", "1.99.99"));
        assert!(!newer("1.0.0", "1.0.0"));
        assert!(!newer("1.0.0+b2", "1.0.0+b1"), "build data has no order");
        assert!(!newer("1.0.0", "1.1.0"), "no downgrade");
        assert!(!newer("1.0.0", "1.1.0-rc.1"), "no downgrade");
        assert!(!newer("1.1.0-rc.2", "1.0.0"), "no pre-release");
    }

    #[test]
    fn githubs_answer_is_read() {
        let r = Release::parse(&answer("1.1.0", &[("a.tar.gz", 7)])).unwrap();
        assert_eq!(r.version, v("1.1.0"));
        assert_eq!(
            r.page,
            "https://github.com/kosbrown/terrane/releases/tag/v1.1.0"
        );
        let a = r.asset("a.tar.gz").unwrap();
        assert_eq!(a.size, 7);
        assert_eq!(
            a.url,
            "https://github.com/kosbrown/terrane/releases/download/v1.1.0/a.tar.gz"
        );
        assert!(r.asset("b.tar.gz").is_none());
        let arch = std::env::consts::ARCH;
        assert_eq!(r.package_name(), format!("terrane-1.1.0-linux-{arch}"));
        assert_eq!(r.app_image_name(), format!("Terrane-1.1.0-{arch}.AppImage"));
    }

    #[test]
    fn answers_that_do_not_fit_are_refused() {
        let good = String::from_utf8(answer("1.1.0", &[("a.tar.gz", 7)])).unwrap();
        for (from, to) in [
            ("\"v1.1.0\"", "\"latest\""),
            ("\"draft\":false", "\"draft\":true"),
            ("\"prerelease\":false", "\"prerelease\":true"),
            ("terrane/releases/tag", "other/releases/tag"),
            ("tag_name", "name_of_tag"),
        ] {
            let bad = good.replace(from, to);
            assert_ne!(bad, good, "{from}");
            assert!(Release::parse(bad.as_bytes()).is_err(), "{to}");
        }
        for text in ["", "[]", "{}", "<html>"] {
            assert!(Release::parse(text.as_bytes()).is_err(), "{text}");
        }
        // a file from another place is left out
        let elsewhere = good.replace(
            "https://github.com/kosbrown/terrane/releases/download",
            "http://x",
        );
        let r = Release::parse(elsewhere.as_bytes()).unwrap();
        assert!(r.assets.is_empty());
    }

    #[test]
    fn only_addresses_of_the_repository_are_ours() {
        assert!(is_ours(
            "https://github.com/kosbrown/terrane/releases/tag/v1.1.0"
        ));
        for url in [
            "http://github.com/kosbrown/terrane/releases",
            "https://github.com/kosbrown/terrane",
            "https://github.com/kosbrown/terrane-x/releases",
            "https://github.com/kosbrown/terrane/../../x/y",
            "https://github.com/kosbrown/terrane/%2e%2e/x",
            "https://github.com/kosbrown/terrane/a b",
            "https://github.com/kosbrown/terrane/?x=1",
            "https://github.com@example.com/kosbrown/terrane/",
            "file:///etc/passwd",
            "",
        ] {
            assert!(!is_ours(url), "{url}");
        }
    }

    #[test]
    fn checksum_files_are_read() {
        let hex = "0f".repeat(32);
        assert_eq!(
            parse_checksum(&format!("{hex}  a.zip\n"), "a.zip"),
            Some([15; 32])
        );
        assert_eq!(
            parse_checksum(&format!("{} *a.zip\n", hex.to_uppercase()), "a.zip"),
            Some([15; 32])
        );
        for text in [
            format!("{hex}  b.zip"),
            hex.clone(),
            format!("{}  a.zip", &hex[2..]),
            format!("{}zz  a.zip", &hex[2..]),
            format!("{hex}  a.zip more"),
            String::new(),
        ] {
            assert_eq!(parse_checksum(&text, "a.zip"), None, "{text}");
        }
    }
}
