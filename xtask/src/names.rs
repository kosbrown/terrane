//! Name deny-list check (plan section 3 and gate G1).
//!
//! `tools/names/deny.txt` lists names of existing products that must not appear anywhere in
//! the repository: node labels, type ids, template names, docs headings, code and comments.
//! One name per line; `#` starts a comment. A name matches a run of words in a text line,
//! written with spaces, `_`, `-`, `.`, in camelCase or joined into one word, ignoring case:
//! the entry `Example Name` matches "example name", "Example_Name", "ExampleName" and
//! "examplename", but not "examplenames" or "an example".

use std::path::{Path, PathBuf};
use std::process::Command;

/// One deny-list entry: the original text and its lower-case words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DenyName {
    pub text: String,
    pub words: Vec<String>,
}

/// A deny-listed name found in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub path: PathBuf,
    pub line: usize,
    pub name: String,
}

/// Splits text into lower-case words at every non-alphanumeric character and at
/// lower-to-upper camelCase boundaries.
pub fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for c in text.chars() {
        if c.is_alphanumeric() {
            if c.is_uppercase() && prev_lower && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev_lower = c.is_lowercase() || c.is_numeric();
            cur.extend(c.to_lowercase());
        } else {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev_lower = false;
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Parses the deny-list text. Blank lines and `#` comments are skipped.
pub fn parse_deny(text: &str) -> Vec<DenyName> {
    text.lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
        .filter(|l| !l.is_empty())
        .map(|l| DenyName {
            text: l.to_string(),
            words: words(l),
        })
        .filter(|d| !d.words.is_empty())
        .collect()
}

/// Returns the deny-listed names that occur in one line of text.
pub fn match_line<'a>(line: &str, deny: &'a [DenyName]) -> Vec<&'a DenyName> {
    let w = words(line);
    deny.iter()
        .filter(|d| {
            let n = d.words.len();
            let joined: String = d.words.concat();
            let seq = n <= w.len()
                && w.windows(n)
                    .any(|win| win.iter().zip(&d.words).all(|(a, b)| a == b));
            seq || w.contains(&joined)
        })
        .collect()
}

/// Scans the given files (paths relative to `root`). Files that are not UTF-8 text are skipped.
pub fn scan(root: &Path, files: &[PathBuf], deny: &[DenyName]) -> Vec<Finding> {
    let mut out = Vec::new();
    for f in files {
        let Ok(bytes) = std::fs::read(root.join(f)) else {
            continue;
        };
        if bytes.contains(&0) {
            continue;
        }
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        for (i, line) in text.lines().enumerate() {
            for d in match_line(line, deny) {
                out.push(Finding {
                    path: f.clone(),
                    line: i + 1,
                    name: d.text.clone(),
                });
            }
        }
    }
    out
}

/// Files in the repository: tracked plus untracked files that are not ignored.
pub fn repo_files(root: &Path) -> Result<Vec<PathBuf>, String> {
    let o = Command::new("git")
        .args([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .current_dir(root)
        .output()
        .map_err(|e| format!("git ls-files: {e}"))?;
    if !o.status.success() {
        return Err(format!(
            "git ls-files failed: {}",
            String::from_utf8_lossy(&o.stderr)
        ));
    }
    let mut v: Vec<PathBuf> = o
        .stdout
        .split(|b| *b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| PathBuf::from(String::from_utf8_lossy(s).into_owned()))
        .collect();
    v.sort();
    v.dedup();
    Ok(v)
}

pub const DENY_FILE: &str = "tools/names/deny.txt";

/// The full check: reads the deny list and scans every repository file except the list itself.
pub fn check(root: &Path) -> Result<Vec<Finding>, String> {
    let text =
        std::fs::read_to_string(root.join(DENY_FILE)).map_err(|e| format!("{DENY_FILE}: {e}"))?;
    let deny = parse_deny(&text);
    if deny.is_empty() {
        return Err(format!("{DENY_FILE} has no names"));
    }
    let files: Vec<PathBuf> = repo_files(root)?
        .into_iter()
        .filter(|p| p != Path::new(DENY_FILE))
        .collect();
    Ok(scan(root, &files, &deny))
}

/// Runs [`check`], prints one `<path>:<line>: deny-listed name` line per hit and returns the
/// number of hits.
pub fn report(root: &Path) -> Result<usize, String> {
    let found = check(root)?;
    for x in &found {
        println!(
            "{}:{}: deny-listed name `{}`",
            x.path.display(),
            x.line,
            x.name
        );
    }
    Ok(found.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deny() -> Vec<DenyName> {
        parse_deny("# comment\n\nPlanted Product  # trailing comment\nQZX9\n")
    }

    #[test]
    fn words_split_camel_and_separators() {
        assert_eq!(
            words("PlantedProduct_x-y.z 9"),
            ["planted", "product", "x", "y", "z", "9"]
        );
        assert_eq!(words("QZX9node"), ["qzx9node"]);
        assert!(words(" -_ ").is_empty());
    }

    #[test]
    fn parse_skips_comments_and_blanks() {
        let d = deny();
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].text, "Planted Product");
        assert_eq!(d[0].words, ["planted", "product"]);
    }

    #[test]
    fn matches_all_spellings() {
        let d = deny();
        for line in [
            "a planted product here",
            "PlantedProduct",
            "planted_product",
            "PLANTED-PRODUCT",
            "plantedproduct",
            "label: \"Planted.Product\"",
            "qzx9",
        ] {
            assert_eq!(match_line(line, &d).len(), 1, "{line}");
        }
    }

    #[test]
    fn no_match_inside_words_or_partial() {
        let d = deny();
        for line in [
            "plantedproducts",
            "planted",
            "product planted",
            "transplanted product",
            "qzx90",
            "",
        ] {
            assert!(match_line(line, &d).is_empty(), "{line}");
        }
    }

    #[test]
    fn planted_name_fails_the_scan() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("clean.rs"), "fn main() {}\n").expect("write");
        std::fs::write(
            dir.path().join("node.rs"),
            "// ok\nconst LABEL: &str = \"Planted Product\";\n",
        )
        .expect("write");
        std::fs::write(dir.path().join("bin.dat"), [0u8, 159, 146, 150]).expect("write");
        let files = vec![
            PathBuf::from("clean.rs"),
            PathBuf::from("node.rs"),
            PathBuf::from("bin.dat"),
            PathBuf::from("missing.rs"),
        ];
        let f = scan(dir.path(), &files, &deny());
        assert_eq!(
            f,
            vec![Finding {
                path: PathBuf::from("node.rs"),
                line: 2,
                name: "Planted Product".into()
            }]
        );
    }

    #[test]
    fn real_deny_list_parses_and_catches_its_own_names() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let text = std::fs::read_to_string(root.join(DENY_FILE)).expect("deny list");
        let d = parse_deny(&text);
        assert!(d.len() >= 10);
        for n in &d {
            assert!(
                match_line(&format!("x {} y", n.text), &d)
                    .iter()
                    .any(|m| m.text == n.text),
                "{}",
                n.text
            );
        }
    }
}
