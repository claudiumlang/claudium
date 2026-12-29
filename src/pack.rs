//! Packages: folders of `.cld` files that come from git. The file
//! `claudium.packages` in a project's folder names each one, says where it comes
//! from, and pins it to one commit, whose hash git checks after downloading.
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const LIST: &str = "claudium.packages";
const HEAD: &str = "# Packages this program uses: name, address, commit, version.\n# `claudium add NAME ADDRESS [VERSION]` adds and updates them.\n";

/// Variables that tie git to one repository, as `git rev-parse --local-env-vars` lists them.
const LOCAL: [&str; 15] = [
    "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_CONFIG", "GIT_CONFIG_PARAMETERS", "GIT_CONFIG_COUNT", "GIT_OBJECT_DIRECTORY",
    "GIT_DIR", "GIT_WORK_TREE", "GIT_IMPLICIT_WORK_TREE", "GIT_GRAFT_FILE", "GIT_INDEX_FILE", "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE", "GIT_PREFIX", "GIT_SHALLOW_FILE", "GIT_COMMON_DIR",
];

#[derive(Clone, PartialEq, Debug)]
pub struct Package {
    pub name: String,
    pub url: String,
    pub commit: String,
    pub version: String,
}

/// Everything here ends up in commands and paths, and may come from strangers.
fn check(p: &Package) -> Result<(), String> {
    let word = |s: &str| s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'));
    if p.name.is_empty() || !word(&p.name) || p.name.starts_with('-') || p.name == "std" {
        return Err(format!("`{}` cannot be the name of a package: use small letters, digits, `-` and `_`", p.name));
    }
    let safe = p.url.starts_with("https://") || p.url.starts_with("ssh://") || p.url.starts_with("git@") || !p.url.starts_with('-') && Path::new(&p.url).is_absolute();
    if !safe || p.url.contains(|c: char| c.is_whitespace() || c.is_control()) {
        return Err(format!("`{}` is not an address of a package: use https://..., ssh://..., git@... or the full path of a folder", p.url));
    }
    if p.commit.len() != 40 || !p.commit.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(format!("`{}` is not a commit: it takes 40 hexadecimal digits", p.commit));
    }
    Ok(())
}
pub fn read(file: &Path) -> Result<Vec<Package>, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    let mut all: Vec<Package> = vec![];
    for (i, l) in text.lines().enumerate() {
        let w: Vec<&str> = l.split_whitespace().collect();
        if w.is_empty() || w[0].starts_with('#') {
            continue;
        }
        let bad = |m: String| format!("{}:{}: {m}", file.display(), i + 1);
        let [name, url, commit, version @ ..] = &w[..] else { return Err(bad("expected a name, an address and a commit".into())) };
        let p = Package { name: name.to_string(), url: url.to_string(), commit: commit.to_string(), version: version.join(" ") };
        check(&p).map_err(bad)?;
        if all.iter().any(|q| q.name == p.name) {
            return Err(bad(format!("`{}` is listed twice", p.name)));
        }
        all.push(p);
    }
    Ok(all)
}
/// The list that applies to files in this folder: the nearest one above.
pub fn find(dir: &Path) -> Option<PathBuf> {
    let full = if dir.as_os_str().is_empty() { std::env::current_dir().ok()? } else { dir.canonicalize().ok()? };
    full.ancestors().map(|d| d.join(LIST)).find(|p| p.is_file())
}
fn git(dir: Option<&Path>, args: &[&str]) -> Result<String, String> {
    let mut c = Command::new("git");
    // Never ask for a password in the middle of a build.
    c.args(["-c", "core.symlinks=false", "-c", "protocol.ext.allow=never"]).args(args).env("GIT_TERMINAL_PROMPT", "0").stdin(Stdio::null());
    // Hooks run with these set, and git would then work on that repository instead of on
    // the folder it is started in.
    LOCAL.iter().for_each(|v| { c.env_remove(v); });
    if let Some(d) = dir {
        c.current_dir(d);
    }
    match c.output() {
        Ok(r) if r.status.success() => Ok(String::from_utf8_lossy(&r.stdout).into_owned()),
        Ok(r) => Err(String::from_utf8_lossy(&r.stderr).trim().to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err("packages need `git`, which was not found".into()),
        Err(e) => Err(format!("cannot run git: {e}")),
    }
}
/// Where the files of a package are, after downloading it if necessary.
pub fn folder(p: &Package) -> Result<PathBuf, String> {
    let all = crate::cache::home().ok_or("cannot tell where to keep packages: there is no home folder")?.join("claudium/packages");
    let dir = all.join(&p.commit);
    if dir.is_dir() {
        return Ok(dir);
    }
    eprintln!("downloading {} from {}", p.name, p.url);
    let failed = |e: String| format!("cannot download the package `{}`:\n{e}", p.name);
    // Built up elsewhere, so that a half finished download is never used.
    let temp = all.join(format!("{}.{}", p.commit, std::process::id()));
    std::fs::create_dir_all(&temp).map_err(|e| failed(format!("{}: {e}", temp.display())))?;
    let r = (|| {
        git(Some(&temp), &["init", "--quiet", "--template="])?;
        // Not every server hands out a single commit.
        if git(Some(&temp), &["fetch", "--quiet", "--depth", "1", "--", &p.url, &p.commit]).is_err() {
            git(Some(&temp), &["fetch", "--quiet", "--", &p.url, "+refs/heads/*:refs/remotes/o/*", "+refs/tags/*:refs/tags/*"])?;
        }
        git(Some(&temp), &["checkout", "--quiet", "--detach", &p.commit])?;
        let e = |e: std::io::Error| e.to_string();
        std::fs::remove_dir_all(temp.join(".git")).map_err(e)?;
        match std::fs::rename(&temp, &dir) {
            // Another build was faster.
            Err(_) if dir.is_dir() => Ok(()),
            r => r.map_err(e),
        }
    })();
    let _ = std::fs::remove_dir_all(&temp);
    r.map_err(failed)?;
    Ok(dir)
}
/// `claudium add`: finds the commit behind a version and writes it down.
pub fn add(name: &str, url: &str, version: Option<&str>) -> Result<(), String> {
    let mut p = Package { name: name.into(), url: url.into(), commit: "0".repeat(40), version: version.unwrap_or("").into() };
    check(&p)?;
    if p.version.contains(char::is_whitespace) || p.version.starts_with('-') {
        return Err(format!("`{}` is not a version", p.version));
    }
    if Path::new(name).is_dir() || Path::new(&format!("{name}.cld")).is_file() {
        return Err(format!("there already is a file or folder called `{name}` here; choose another name for the package"));
    }
    if p.version.len() == 40 && p.version.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        p.commit = std::mem::take(&mut p.version);
    } else {
        let refs = git(None, &["ls-remote", "--", url])?;
        let find = |want: String| refs.lines().filter_map(|l| l.split_once('\t')).find(|r| r.1 == want).map(|r| r.0.to_string());
        let v = &p.version;
        // `^{}` is the commit that a signed or described tag stands for.
        let all = if v.is_empty() { vec!["HEAD".into()] } else { vec![format!("refs/tags/{v}^{{}}"), format!("refs/tags/{v}"), format!("refs/heads/{v}")] };
        p.commit = all.into_iter().find_map(find).ok_or(format!("{url} has no version `{}`", if v.is_empty() { "HEAD" } else { v }))?;
    }
    check(&p)?;
    folder(&p)?;
    let list = find(Path::new("")).unwrap_or(LIST.into());
    let old = if list.exists() { read(&list)? } else { vec![] };
    let line = format!("{} {} {} {}", p.name, p.url, p.commit, p.version).trim_end().to_string();
    let mut text = if list.exists() { std::fs::read_to_string(&list).map_err(|e| e.to_string())? } else { HEAD.into() };
    if old.iter().any(|q| q.name == p.name) {
        text = text.lines().map(|l| if l.split_whitespace().next() == Some(name) { &line } else { l }.to_string() + "\n").collect();
    } else {
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text += &(line + "\n");
    }
    crate::save(&list, &text).map_err(|e| format!("cannot write {}: {e}", list.display()))?;
    println!("{name} is at commit {}", &p.commit[..12]);
    Ok(())
}
