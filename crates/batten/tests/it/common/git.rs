//! The `git` CLI forms the suite's fixtures spell, answered IN THIS PROCESS.
//!
//! [`super::git_in`] used to spawn `git`; a spawn is banned workspace-wide
//! (`disallowed_methods` on `std::process::Command::new`). [`run`] dispatches the
//! same argv over `gix` instead and answers what git would have printed on
//! stdout, or an `Err` naming why git would have failed.
//!
//! **Only the flag combinations the suite spells are implemented.** Anything
//! else is an `Err`, never a guess: a form git has but this module does not is
//! `"git_in: <form> has no in-process form"`, so the call site that needs it is
//! named the first time it runs.
//!
//! The identity is the one `git_command` pins with `-c` (`t` /
//! `t@example.com`, which outranks any `user.*` a fixture configures, exactly as
//! git's `-c` does), and a call's own leading `-c key=value` pairs outrank that.
//! Config is the repository's own file only: no global or system file is read,
//! which is what `GIT_CONFIG_GLOBAL=/dev/null` bought the spawned git.
//!
//! Hooks do not run: a commit made here is a commit made with `--no-verify`.
use std::fmt::Write as _;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use gix::bstr::{BString, ByteSlice};
use gix::index::entry::{Mode, Stat};
use gix::objs::Write as _;
use gix::objs::tree::EntryKind;
use gix::refs::transaction::{Change, LogChange, PreviousValue, RefEdit, RefLog};
use gix::{ObjectId, Repository};

type R<T> = Result<T, String>;

/// The `-c` pins `git_command` passes, in its order: later ones win.
const PINNED: &[(&str, &str)] = &[
    ("user.email", "t@example.com"),
    ("user.name", "t"),
    ("init.defaultBranch", "main"),
];

fn no_form(args: &[&str]) -> String {
    format!("git_in: `git {}` has no in-process form", args.join(" "))
}

fn s<E: std::fmt::Display>(err: E) -> String {
    err.to_string()
}

/// Run `args` as `git -C dir args` would, answering its stdout without the
/// trailing newlines.
pub(crate) fn run(dir: &Path, args: &[&str]) -> R<String> {
    run_with(dir, args, &[])
}

/// [`run`] under the environment a fixture gave a spawned git. The commit
/// dates become gix's own date overrides; `GIT_CEILING_DIRECTORIES` and
/// `GIT_CONFIG_NOSYSTEM` already hold, the config being repo-local alone. Any
/// other variable has no in-process form.
pub(crate) fn run_with(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> R<String> {
    let mut overrides: Vec<(String, String)> = PINNED
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    let mut global = None;
    let mut index_file = None;
    for (name, value) in env {
        let key = match *name {
            "GIT_CONFIG_GLOBAL" => {
                global = Some(PathBuf::from(value));
                continue;
            }
            "GIT_AUTHOR_DATE" => "gitoxide.commit.authorDate",
            "GIT_COMMITTER_DATE" => "gitoxide.commit.committerDate",
            "GIT_AUTHOR_NAME" => "author.name",
            "GIT_AUTHOR_EMAIL" => "author.email",
            "GIT_COMMITTER_NAME" => "committer.name",
            "GIT_COMMITTER_EMAIL" => "committer.email",
            "GIT_CEILING_DIRECTORIES" | "GIT_CONFIG_NOSYSTEM" => continue,
            "GIT_INDEX_FILE" => {
                index_file = Some(PathBuf::from(value));
                continue;
            }
            _ => {
                return Err(format!(
                    "git_in: `{name}` has no in-process form: `git {}`",
                    args.join(" ")
                ));
            }
        };
        overrides.push((key.to_owned(), (*value).to_owned()));
    }
    let mut rest = args;
    while let ["-c", pair, tail @ ..] = rest {
        let (key, value) = pair.split_once('=').unwrap_or((pair, "true"));
        overrides.push((key.to_owned(), value.to_owned()));
        rest = tail;
    }
    let Some((verb, tail)) = rest.split_first() else {
        return Err(no_form(args));
    };
    let git = Git {
        dir: dir.to_path_buf(),
        overrides,
        all: args,
        global,
        index_file,
    };
    let out = match *verb {
        "init" => git.init(tail),
        "clone" => git.clone(tail),
        "config" => git.config(tail),
        "remote" => git.remote(tail),
        "add" => git.add(tail),
        "rm" => git.rm(tail),
        "mv" => git.mv(tail),
        "commit" => git.commit(tail),
        "commit-tree" => git.commit_tree(tail),
        "write-tree" => git.write_tree_cmd(),
        "update-index" => git.update_index(tail),
        "hash-object" => git.hash_object(tail),
        "cat-file" => git.cat_file(tail),
        "checkout" => match tail {
            ["-q", "--orphan", name] => git.checkout_orphan(name),
            _ => git.checkout(tail),
        },
        "branch" => git.branch(tail),
        "tag" => git.tag(tail),
        "reset" => git.reset(tail),
        "update-ref" => git.update_ref(tail),
        "symbolic-ref" => git.symbolic_ref(tail),
        "rev-parse" => git.rev_parse(tail),
        "rev-list" => git.rev_list(tail),
        "merge-base" => git.merge_base(tail),
        "for-each-ref" => git.for_each_ref(tail),
        "ls-tree" => git.ls_tree(tail),
        "ls-files" => git.ls_files(tail),
        "status" => git.status(tail),
        "diff" => git.diff(tail),
        "log" => git.log(tail),
        "show" => git.show(tail),
        "describe" => git.describe(tail),
        "grep" => git.grep(tail),
        "check-ignore" => git.check_ignore(tail),
        "read-tree" => git.read_tree(tail),
        "count-objects" => git.count_objects(tail),
        "merge" => git.merge(tail),
        "cherry-pick" => git.cherry_pick(tail),
        "revert" => git.revert(tail),
        "rebase" => git.rebase(tail),
        "push" => git.push(tail),
        "fetch" => git.fetch(tail),
        "worktree" => git.worktree(tail),
        _ => Err(no_form(args)),
    };
    Ok(out?.trim_end_matches('\n').to_owned())
}

/// Split clustered short flags (`-qam` into `-q -a -m`) for verbs whose
/// short flags are all single letters.
fn unclustered(args: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut literal = false;
    for arg in args {
        if literal || *arg == "--" {
            literal = true;
            out.push((*arg).to_owned());
            continue;
        }
        match arg.strip_prefix('-') {
            Some(flags)
                if flags.len() > 1
                    && !flags.starts_with('-')
                    && flags.chars().all(|c| c.is_ascii_alphabetic()) =>
            {
                out.extend(flags.chars().map(|c| format!("-{c}")));
            }
            _ => out.push((*arg).to_owned()),
        }
    }
    out
}

struct Git<'a> {
    dir: PathBuf,
    overrides: Vec<(String, String)>,
    all: &'a [&'a str],
    /// `GIT_CONFIG_GLOBAL`: the file a read that misses local config falls
    /// back to, as git's own scope order has it.
    global: Option<PathBuf>,
    /// `GIT_INDEX_FILE`: the index this call reads and writes, where the
    /// call named one. A value on the call, never thread-local state (AU5).
    index_file: Option<PathBuf>,
}

/// `git checkout`'s parsed argv ([`Git::checkout_args`]).
#[derive(Default)]
struct CheckoutArgs {
    /// `-b`/`-B <name>`: the branch made, and whether `-B` resets it.
    create: Option<(String, bool)>,
    /// `--detach`.
    detach: bool,
    /// The paths after `--`, where given.
    paths: Option<Vec<String>>,
    /// Every other argument, in order.
    positional: Vec<String>,
}

/// The index file `git`'s call named, if any ([`index_path`]).
fn index_of<'a>(git: &'a Git<'_>) -> Option<&'a Path> {
    git.index_file.as_deref()
}

/// A flattened tree: every non-tree path with its kind and id.
type Flat = BTreeMap<BString, (EntryKind, ObjectId)>;
/// An index as a map: path to mode, id and stat.
type Staged = BTreeMap<BString, (Mode, ObjectId, Stat)>;

/// A [`Staged`] entry added with intent (`add -N`): no content yet. On disk it
/// is the empty blob with git's intent-to-add flag; nothing commits it, and
/// status reports it as added in the work tree (` A`).
const INTENT: ObjectId = ObjectId::null(gix::hash::Kind::Sha1);

impl Git<'_> {
    fn unsupported<T>(&self) -> R<T> {
        Err(no_form(self.all))
    }

    fn path(&self, rel: &str) -> PathBuf {
        let p = Path::new(rel);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            self.dir.join(p)
        }
    }

    // ---------------------------------------------------------------- open

    fn root(&self) -> R<PathBuf> {
        let mut at = Some(self.dir.as_path());
        while let Some(dir) = at {
            if dir.join(".git").exists()
                || (dir.join("HEAD").is_file() && dir.join("objects").is_dir())
            {
                return Ok(dir.to_path_buf());
            }
            at = dir.parent();
        }
        Err(format!(
            "fatal: not a git repository: {}",
            self.dir.display()
        ))
    }

    fn open(&self) -> R<Repository> {
        let root = self.root()?;
        self.open_at(&root)
    }

    fn open_at(&self, root: &Path) -> R<Repository> {
        let cli: Vec<String> = self
            .overrides
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        gix::open_opts(root, gix::open::Options::isolated().cli_overrides(cli))
            .map_err(|err| format!("could not open {}: {err}", root.display()))
    }

    /// The path of `self.dir` below the worktree root, `/`-terminated or empty.
    fn prefix(&self, repo: &Repository) -> String {
        let Some(top) = repo.workdir() else {
            return String::new();
        };
        let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        canon(&self.dir)
            .strip_prefix(canon(top))
            .ok()
            .map(|rel| rel.to_string_lossy().into_owned())
            .filter(|rel| !rel.is_empty())
            .map_or_default(|rel| format!("{rel}/"))
    }

    /// A pathspec relative to `self.dir`, as a repo-relative path (`""` = all).
    fn spec(&self, repo: &Repository, arg: &str) -> String {
        let joined = format!("{}{arg}", self.prefix(repo));
        let mut parts: Vec<&str> = Vec::new();
        for part in joined.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                other => parts.push(other),
            }
        }
        parts.join("/")
    }

    // --------------------------------------------------------- the config

    fn config_file(repo: &Repository) -> PathBuf {
        repo.common_dir().join("config")
    }

    /// The value `key` reads: a `-c` override first, then the repository file.
    fn config_get(&self, repo: &Repository, key: &str) -> Option<String> {
        if let Some((_, v)) = self.overrides.iter().rev().find(|(k, _)| key_eq(k, key)) {
            return Some(v.clone());
        }
        config_read(&Self::config_file(repo), key).or_else(|| {
            self.global
                .as_deref()
                .and_then(|global| config_read(global, key))
        })
    }

    fn config_bool(&self, repo: &Repository, key: &str, default: bool) -> bool {
        self.config_get(repo, key).map_or(default, |v| {
            matches!(
                v.to_ascii_lowercase().as_str(),
                "true" | "yes" | "on" | "1" | ""
            )
        })
    }

    // ------------------------------------------------------------ objects

    /// The author a commit takes: `repo.author()`, so `GIT_AUTHOR_DATE` dates
    /// it apart from the committer.
    fn author(repo: &Repository) -> R<gix::actor::Signature> {
        repo.author()
            .ok_or_else(|| "no author".to_owned())?
            .map_err(s)?
            .to_owned()
            .map_err(s)
    }

    fn who(repo: &Repository) -> R<gix::actor::Signature> {
        repo.committer()
            .ok_or_else(|| "no committer".to_owned())?
            .map_err(s)?
            .to_owned()
            .map_err(s)
    }

    fn resolve(index_file: Option<&Path>, repo: &Repository, spec: &str) -> R<ObjectId> {
        if let Some(path) = spec.strip_prefix(':') {
            let staged = staged(index_file, repo)?;
            return staged
                .get(path.as_bytes().as_bstr())
                .map(|(_, id, _)| *id)
                .ok_or_else(|| format!("fatal: path '{path}' is not in the index"));
        }
        if let Some(rest) = spec.strip_prefix("FETCH_HEAD") {
            let text =
                batten::fsio::stream::source_text(repo.git_dir().join("FETCH_HEAD")).map_err(s)?;
            let hex = text.split_whitespace().next().unwrap_or_default();
            let id = ObjectId::from_hex(hex.as_bytes()).map_err(s)?;
            if rest.is_empty() {
                return Ok(id);
            }
            return Self::resolve(index_file, repo, &format!("{id}{rest}"));
        }
        repo.rev_parse_single(spec)
            .map(gix::Id::detach)
            .map_err(|err| format!("fatal: bad revision '{spec}': {err}"))
    }

    fn peel_commit(repo: &Repository, mut id: ObjectId) -> R<ObjectId> {
        loop {
            let object = repo.find_object(id).map_err(s)?;
            match object.kind {
                gix::objs::Kind::Commit => return Ok(id),
                gix::objs::Kind::Tag => id = object.into_tag().target_id().map_err(s)?.detach(),
                other => return Err(format!("{id} is a {other}, not a commit")),
            }
        }
    }

    fn commit_of(index_file: Option<&Path>, repo: &Repository, spec: &str) -> R<ObjectId> {
        Self::peel_commit(repo, Self::resolve(index_file, repo, spec)?)
    }

    fn tree_of(repo: &Repository, commit: ObjectId) -> R<ObjectId> {
        Ok(repo
            .find_commit(commit)
            .map_err(s)?
            .tree_id()
            .map_err(s)?
            .detach())
    }

    fn head_tree(repo: &Repository) -> R<ObjectId> {
        match repo.head_id() {
            Ok(id) => Self::tree_of(repo, id.detach()),
            Err(_) => Ok(ObjectId::empty_tree(repo.object_hash())),
        }
    }

    fn head_id(repo: &Repository) -> Option<ObjectId> {
        repo.head_id().ok().map(gix::Id::detach)
    }

    /// `HEAD`'s branch, full name, if attached.
    fn head_branch(repo: &Repository) -> Option<String> {
        repo.head_name()
            .ok()
            .flatten()
            .map(|n| n.as_bstr().to_string())
    }

    fn write_commit(
        &self,
        repo: &Repository,
        tree: ObjectId,
        parents: Vec<ObjectId>,
        message: &str,
        author: Option<gix::actor::Signature>,
    ) -> R<ObjectId> {
        if self.config_bool(repo, "commit.gpgsign", false) {
            return Err(format!(
                "git_in: a signed commit (`commit.gpgsign` set) has no in-process form: `git {}`",
                self.all.join(" ")
            ));
        }
        let committer = Self::who(repo)?;
        let commit = gix::objs::Commit {
            tree,
            parents: parents.into_iter().collect(),
            author: match author {
                Some(author) => author,
                None => Self::author(repo)?,
            },
            committer,
            encoding: None,
            message: message.into(),
            extra_headers: Vec::new(),
        };
        Ok(repo.write_object(&commit).map_err(s)?.detach())
    }

    // --------------------------------------------------------------- refs

    fn set_ref(
        repo: &Repository,
        name: &str,
        target: gix::refs::Target,
        deref: bool,
        why: &str,
    ) -> R<()> {
        let me = Self::who(repo)?;
        let mut buf = gix::date::parse::TimeBuf::default();
        repo.edit_references_as(
            [RefEdit {
                change: Change::Update {
                    log: LogChange {
                        mode: RefLog::AndReference,
                        force_create_reflog: false,
                        message: why.into(),
                    },
                    expected: PreviousValue::Any,
                    new: target,
                },
                name: name.try_into().map_err(s)?,
                deref,
            }],
            Some(me.to_ref(&mut buf)),
        )
        .map_err(s)?;
        Ok(())
    }

    fn point(repo: &Repository, name: &str, id: ObjectId, why: &str) -> R<()> {
        Self::set_ref(
            repo,
            name,
            gix::refs::Target::Object(id),
            name == "HEAD",
            why,
        )
    }

    fn attach(repo: &Repository, name: &str, why: &str) -> R<()> {
        let old = Self::head_id(repo);
        Self::set_ref(
            repo,
            "HEAD",
            gix::refs::Target::Symbolic(name.try_into().map_err(s)?),
            false,
            why,
        )?;
        // HEAD'S OWN REFLOG LINE, AS GIT WRITES ON EVERY CHECKOUT: gix logs no
        // symbolic change, and `checkout -` reads the previous branch from it.
        let null = ObjectId::null(gix::hash::Kind::Sha1);
        let new = Self::ref_id(repo, name).unwrap_or(null);
        let mut line = format!("{} {new} ", old.unwrap_or(null));
        let mut signed = Vec::new();
        Self::who(repo)?
            .to_ref(&mut gix::date::parse::TimeBuf::default())
            .write_to(&mut signed)
            .map_err(s)?;
        line.push_str(&String::from_utf8_lossy(&signed));
        let _ = writeln!(line, "\t{why}");
        let logs = repo.git_dir().join("logs");
        std::fs::create_dir_all(&logs).map_err(s)?;
        std::io::Write::write_all(
            &mut std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(logs.join("HEAD"))
                .map_err(s)?,
            line.as_bytes(),
        )
        .map_err(s)
    }

    fn drop_ref(repo: &Repository, name: &str) -> R<()> {
        let me = Self::who(repo)?;
        let mut buf = gix::date::parse::TimeBuf::default();
        repo.edit_references_as(
            [RefEdit {
                change: Change::Delete {
                    expected: PreviousValue::Any,
                    log: RefLog::AndReference,
                },
                name: name.try_into().map_err(s)?,
                deref: false,
            }],
            Some(me.to_ref(&mut buf)),
        )
        .map_err(s)?;
        Ok(())
    }

    fn ref_id(repo: &Repository, name: &str) -> Option<ObjectId> {
        let mut reference = repo.try_find_reference(name).ok()??;
        reference.peel_to_id().ok().map(gix::Id::detach)
    }

    /// Every ref under `refs/`, with the id it names (not peeled past a tag).
    fn all_refs(repo: &Repository) -> R<BTreeMap<String, ObjectId>> {
        let mut out = BTreeMap::new();
        let platform = repo.references().map_err(s)?;
        for reference in platform.all().map_err(s)? {
            let reference = reference.map_err(s)?;
            let name = reference.name().as_bstr().to_string();
            if !name.starts_with("refs/") {
                continue;
            }
            let id = match reference.target() {
                gix::refs::TargetRef::Object(id) => id.to_owned(),
                gix::refs::TargetRef::Symbolic(_) => {
                    let mut followed = reference.clone();
                    match followed.peel_to_id() {
                        Ok(id) => id.detach(),
                        Err(_) => continue,
                    }
                }
            };
            out.insert(name, id);
        }
        Ok(out)
    }

    fn short_name(full: &str) -> &str {
        ["refs/heads/", "refs/tags/", "refs/remotes/", "refs/"]
            .iter()
            .find_map(|p| full.strip_prefix(p))
            .unwrap_or(full)
    }

    fn is_ancestor(repo: &Repository, ancestor: ObjectId, of: ObjectId) -> bool {
        ancestor == of
            || repo
                .merge_base(ancestor, of)
                .is_ok_and(|base| base.is_some_and(|base| base.detach() == ancestor))
    }

    // ---------------------------------------------------------------- init

    fn init(&self, tail: &[&str]) -> R<String> {
        let mut bare = false;
        let mut branch = None;
        let mut at = None;
        let mut i = 0;
        while i < tail.len() {
            match tail[i] {
                "-q" | "--quiet" => {}
                "--bare" => bare = true,
                "--initial-branch" | "-b" => {
                    i += 1;
                    branch = tail.get(i).copied();
                }
                other if other.starts_with("--initial-branch=") => {
                    branch = other.strip_prefix("--initial-branch=");
                }
                other if !other.starts_with('-') => at = Some(other),
                _ => return self.unsupported(),
            }
            i += 1;
        }
        let dir = at.map_or_else(|| self.dir.clone(), |p| self.path(p));
        std::fs::create_dir_all(&dir).map_err(s)?;
        let exists = if bare {
            dir.join("HEAD").is_file()
        } else {
            dir.join(".git").exists()
        };
        if !exists {
            if bare {
                gix::init_bare(&dir).map_err(s)?;
            } else {
                gix::init(&dir).map_err(s)?;
            }
            let git_dir = if bare { dir.clone() } else { dir.join(".git") };
            let branch = branch.unwrap_or("main");
            std::fs::write(git_dir.join("HEAD"), format!("ref: refs/heads/{branch}\n"))
                .map_err(s)?;
        }
        Ok(String::new())
    }

    // -------------------------------------------------------------- config

    fn config(&self, tail: &[&str]) -> R<String> {
        // `--type=bool` NORMALISES A READ as git does: every spelling of true
        // or false reads `true` or `false`.
        if let Some(rest) = tail.strip_prefix(&["--type=bool"]) {
            let read = self.config(rest)?;
            return match read.trim().to_ascii_lowercase().as_str() {
                "true" | "yes" | "on" | "1" | "" => Ok(String::from("true")),
                "false" | "no" | "off" | "0" => Ok(String::from("false")),
                other => Err(format!("fatal: bad boolean config value '{other}'")),
            };
        }
        // `--global` reads the user scope alone, `GIT_CONFIG_GLOBAL` where set.
        if let ["--global", "--get", key] | ["--global", key] = tail {
            return self
                .global
                .as_deref()
                .and_then(|global| config_read(global, key))
                .ok_or_else(|| format!("config: {key} is not set"));
        }
        let repo = self.open()?;
        let file = Self::config_file(&repo);
        match tail {
            ["--unset" | "--unset-all", key] => {
                if config_edit(&file, key, None)? {
                    Ok(String::new())
                } else {
                    Err(format!("config: {key} is not set"))
                }
            }
            ["--local", key] | ["--local", "--get", key] => {
                config_read(&file, key).ok_or_else(|| format!("config: {key} is not set"))
            }
            ["--get", key] | [key] => self
                .config_get(&repo, key)
                .ok_or_else(|| format!("config: {key} is not set")),
            [key, value] if !key.starts_with('-') => {
                config_edit(&file, key, Some(value))?;
                Ok(String::new())
            }
            _ => self.unsupported(),
        }
    }

    // -------------------------------------------------------------- remote

    fn remote(&self, tail: &[&str]) -> R<String> {
        let repo = self.open()?;
        let file = Self::config_file(&repo);
        match tail {
            [] => Ok(config_subsections(&file, "remote").join("\n")),
            ["add", name, url] => {
                if config_read(&file, &format!("remote.{name}.url")).is_some() {
                    return Err(format!("error: remote {name} already exists."));
                }
                config_edit(&file, &format!("remote.{name}.url"), Some(url))?;
                config_edit(
                    &file,
                    &format!("remote.{name}.fetch"),
                    Some(&format!("+refs/heads/*:refs/remotes/{name}/*")),
                )?;
                Ok(String::new())
            }
            ["set-url", name, url] => {
                config_edit(&file, &format!("remote.{name}.url"), Some(url))?;
                Ok(String::new())
            }
            ["set-head", name, branch] => {
                let target = format!("refs/remotes/{name}/{branch}");
                if Self::ref_id(&repo, &target).is_none() {
                    return Err(format!("error: Not a valid ref: {target}"));
                }
                Self::set_ref(
                    &repo,
                    &format!("refs/remotes/{name}/HEAD"),
                    gix::refs::Target::Symbolic(target.as_str().try_into().map_err(s)?),
                    false,
                    "remote set-head",
                )?;
                Ok(String::new())
            }
            _ => self.unsupported(),
        }
    }

    // ------------------------------------------------------------ the index

    fn add(&self, tail: &[&str]) -> R<String> {
        let repo = self.open()?;
        let mut all = false;
        let mut force = false;
        let mut intent = false;
        let mut specs = Vec::new();
        for arg in tail {
            match *arg {
                "-A" | "--all" => all = true,
                "-f" | "--force" => force = true,
                "-N" | "--intent-to-add" => intent = true,
                "-q" | "--quiet" | "--" => {}
                other if other.starts_with('-') => return self.unsupported(),
                other => specs.push(self.spec(&repo, other)),
            }
        }
        if all && specs.is_empty() {
            specs.push(String::new());
        }
        let mut index = staged(index_of(self), &repo)?;
        let before: std::collections::BTreeSet<BString> = index.keys().cloned().collect();
        let filemode = self.config_bool(&repo, "core.filemode", true);
        let workdir = repo
            .workdir()
            .ok_or("add: a bare repository")?
            .to_path_buf();
        let found = walk(&repo, &workdir, &index)?;
        for spec in &specs {
            let under = |p: &[u8]| covers(spec, p);
            // Tracked paths under the spec: update or remove.
            let tracked: Vec<BString> = index.keys().filter(|p| under(p)).cloned().collect();
            for path in tracked {
                update_entry(&repo, &workdir, &mut index, &path, filemode)?;
            }
            // Untracked, unignored files under the spec.
            let mut hit = false;
            for path in found.iter().filter(|p| under(p)) {
                hit = true;
                if !index.contains_key(path) {
                    update_entry(&repo, &workdir, &mut index, path, filemode)?;
                }
            }
            // An explicitly named file, ignored or not, with -f.
            let full = workdir.join(spec);
            if !spec.is_empty() && full.symlink_metadata().is_ok() && !full.is_dir() {
                let key = BString::from(spec.as_str());
                if !index.contains_key(&key) {
                    if force || hit {
                        update_entry(&repo, &workdir, &mut index, &key, filemode)?;
                    } else {
                        return Err(format!(
                            "The following paths are ignored by one of your .gitignore files: {spec}"
                        ));
                    }
                }
            } else if !spec.is_empty()
                && !hit
                && !index.keys().any(|p| covers(spec, p))
                && full.symlink_metadata().is_err()
            {
                return Err(format!("fatal: pathspec '{spec}' did not match any files"));
            }
        }
        // INTENT TO ADD (`-N`): a path new to the index is recorded with no
        // content yet, as git records it: [`INTENT`] here, the empty blob and
        // the intent-to-add flag on disk ([`write_staged`]).
        if intent {
            for (path, entry) in &mut index {
                if !before.contains(path) {
                    entry.1 = INTENT;
                }
            }
        }
        write_staged(index_of(self), &repo, &index)?;
        Ok(String::new())
    }

    fn rm(&self, tail: &[&str]) -> R<String> {
        let repo = self.open()?;
        let mut cached = false;
        let mut specs = Vec::new();
        for arg in tail {
            match *arg {
                "-q" | "--quiet" | "-r" | "-f" | "--force" | "--" => {}
                "--cached" => cached = true,
                other if other.starts_with('-') => return self.unsupported(),
                other => specs.push(self.spec(&repo, other)),
            }
        }
        let mut index = staged(index_of(self), &repo)?;
        let workdir = repo.workdir().map(Path::to_path_buf);
        for spec in &specs {
            let hits: Vec<BString> = index.keys().filter(|p| covers(spec, p)).cloned().collect();
            if hits.is_empty() {
                return Err(format!("fatal: pathspec '{spec}' did not match any files"));
            }
            for path in hits {
                index.remove(&path);
                if !cached && let Some(top) = &workdir {
                    let full = top.join(path.to_str_lossy().as_ref());
                    if full.symlink_metadata().is_ok() {
                        std::fs::remove_file(&full).map_err(s)?;
                        prune_dirs(top, &full);
                    }
                }
            }
        }
        write_staged(index_of(self), &repo, &index)?;
        Ok(String::new())
    }

    fn mv(&self, tail: &[&str]) -> R<String> {
        let [from, to] = tail else {
            return self.unsupported();
        };
        let repo = self.open()?;
        let workdir = repo.workdir().ok_or("mv: bare")?.to_path_buf();
        let from = self.spec(&repo, from);
        let mut to = self.spec(&repo, to);
        if workdir.join(&to).is_dir() {
            let base = from.rsplit('/').next().unwrap_or(&from);
            to = format!("{to}/{base}");
        }
        let mut index = staged(index_of(self), &repo)?;
        let entry = index
            .remove(from.as_bytes().as_bstr())
            .ok_or_else(|| format!("fatal: not under version control, source={from}"))?;
        let dest = workdir.join(&to);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(s)?;
        }
        std::fs::rename(workdir.join(&from), &dest).map_err(s)?;
        prune_dirs(&workdir, &workdir.join(&from));
        index.insert(
            BString::from(to.as_str()),
            (entry.0, entry.1, stat_of(&dest)),
        );
        write_staged(index_of(self), &repo, &index)?;
        Ok(String::new())
    }

    fn update_index(&self, tail: &[&str]) -> R<String> {
        let repo = self.open()?;
        let mut index = staged(index_of(self), &repo)?;
        match tail {
            [chmod, path] if chmod.starts_with("--chmod=") => {
                let path = self.spec(&repo, path);
                let entry = index
                    .get_mut(path.as_bytes().as_bstr())
                    .ok_or_else(|| format!("fatal: Unable to mark file {path}"))?;
                entry.0 = match *chmod {
                    "--chmod=+x" => Mode::FILE_EXECUTABLE,
                    "--chmod=-x" => Mode::FILE,
                    _ => return self.unsupported(),
                };
            }
            ["--add", "--cacheinfo", info] => {
                let mut parts = info.splitn(3, ',');
                let (Some(mode), Some(id), Some(path)) = (parts.next(), parts.next(), parts.next())
                else {
                    return self.unsupported();
                };
                let mode = mode_from_octal(mode).ok_or_else(|| format!("bad mode {mode}"))?;
                let id = ObjectId::from_hex(id.as_bytes()).map_err(s)?;
                index.insert(BString::from(path), (mode, id, Stat::default()));
            }
            _ => return self.unsupported(),
        }
        write_staged(index_of(self), &repo, &index)?;
        Ok(String::new())
    }

    fn write_tree_cmd(&self) -> R<String> {
        let repo = self.open()?;
        Ok(index_tree(&repo, &staged(index_of(self), &repo)?)?.to_string())
    }

    fn hash_object(&self, tail: &[&str]) -> R<String> {
        let repo = self.open()?;
        let mut write = false;
        let mut kind = gix::objs::Kind::Blob;
        let mut file = None;
        let mut i = 0;
        while i < tail.len() {
            match tail[i] {
                "-w" => write = true,
                "-t" => {
                    i += 1;
                    kind = match tail.get(i).copied() {
                        Some("blob") => gix::objs::Kind::Blob,
                        Some("tree") => gix::objs::Kind::Tree,
                        Some("commit") => gix::objs::Kind::Commit,
                        Some("tag") => gix::objs::Kind::Tag,
                        _ => return self.unsupported(),
                    };
                }
                other if !other.starts_with('-') && file.is_none() => file = Some(other),
                _ => return self.unsupported(),
            }
            i += 1;
        }
        let file = file.ok_or_else(|| no_form(self.all))?;
        let data = batten::fsio::stream::source_bytes(self.path(file)).map_err(s)?;
        let id = if write {
            repo.write_buf(kind, &data).map_err(s)?
        } else {
            gix::objs::compute_hash(repo.object_hash(), kind, &data).map_err(s)?
        };
        Ok(id.to_string())
    }

    fn cat_file(&self, tail: &[&str]) -> R<String> {
        let repo = self.open()?;
        let (spec, want) = match tail {
            ["-p", spec] => (*spec, None),
            [kind, spec] if !kind.starts_with('-') => (*spec, Some(*kind)),
            _ => return self.unsupported(),
        };
        let id = Self::resolve(index_of(self), &repo, spec)?;
        let object = repo.find_object(id).map_err(s)?;
        if let Some(want) = want
            && object.kind.as_bytes() != want.as_bytes()
        {
            return Err(format!("fatal: {spec} is not a {want}"));
        }
        if want.is_none() && object.kind == gix::objs::Kind::Tree {
            return self.unsupported();
        }
        Ok(object.data.to_str_lossy().into_owned())
    }

    // ------------------------------------------------------------ commits

    fn commit(&self, tail: &[&str]) -> R<String> {
        let args = unclustered(tail);
        let mut messages: Vec<String> = Vec::new();
        let (mut stage_all, mut allow_empty, mut amend, mut no_edit) = (false, false, false, false);
        let mut reset_author = false;
        let mut explicit: Option<String> = None;
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "-q" | "--quiet" | "--no-verify" | "-n" => {}
                "-a" | "--all" => stage_all = true,
                "--allow-empty" => allow_empty = true,
                "--amend" => amend = true,
                "--no-edit" => no_edit = true,
                // The amend's author becomes the committer, as git's does.
                "--reset-author" => reset_author = true,
                "--author" => {
                    i += 1;
                    explicit = Some(args.get(i).cloned().ok_or_else(|| no_form(self.all))?);
                }
                "-m" | "--message" => {
                    i += 1;
                    messages.push(args.get(i).cloned().ok_or_else(|| no_form(self.all))?);
                }
                _ => return self.unsupported(),
            }
            i += 1;
        }
        let repo = self.open()?;
        let mut index = staged(index_of(self), &repo)?;
        if stage_all {
            let workdir = repo.workdir().ok_or("commit -a: bare")?.to_path_buf();
            let filemode = self.config_bool(&repo, "core.filemode", true);
            let tracked: Vec<BString> = index.keys().cloned().collect();
            for path in tracked {
                update_entry(&repo, &workdir, &mut index, &path, filemode)?;
            }
            write_staged(index_of(self), &repo, &index)?;
        }
        let tree = index_tree(&repo, &index)?;
        let head = Self::head_id(&repo);
        let (parents, author, message) = if amend {
            let head = head.ok_or("fatal: You have nothing to amend.")?;
            let old = repo.find_commit(head).map_err(s)?;
            let parents: Vec<ObjectId> = old.parent_ids().map(gix::Id::detach).collect();
            let author = old.author().map_err(s)?.to_owned().map_err(s)?;
            let message = if messages.is_empty() || no_edit {
                old.message_raw().map_err(s)?.to_str_lossy().into_owned()
            } else {
                cleanup(&messages.join("\n\n"))
            };
            (parents, (!reset_author).then_some(author), message)
        } else {
            if messages.is_empty() {
                return self.unsupported();
            }
            let parent_tree = Self::head_tree(&repo)?;
            if !allow_empty && parent_tree == tree {
                return Err("nothing to commit, working tree clean".to_owned());
            }
            (
                head.into_iter().collect(),
                None,
                cleanup(&messages.join("\n\n")),
            )
        };
        // `--author "Name <email>"` keeps the date git would give: now.
        let author = match explicit {
            Some(ident) => {
                let (name, email) = ident
                    .trim_end_matches('>')
                    .split_once(" <")
                    .ok_or_else(|| format!("fatal: --author '{ident}' is not 'Name <email>'"))?;
                let mut who = Self::author(&repo)?;
                who.name = name.into();
                who.email = email.into();
                Some(who)
            }
            None => author,
        };
        let id = self.write_commit(&repo, tree, parents, &message, author)?;
        let subject = message.lines().next().unwrap_or_default();
        let why = if amend {
            format!("commit (amend): {subject}")
        } else if head.is_none() {
            format!("commit (initial): {subject}")
        } else {
            format!("commit: {subject}")
        };
        Self::point(&repo, "HEAD", id, &why)?;
        Ok(String::new())
    }

    fn commit_tree(&self, tail: &[&str]) -> R<String> {
        let repo = self.open()?;
        let mut tree = None;
        let mut parents = Vec::new();
        let mut messages = Vec::new();
        let mut i = 0;
        while i < tail.len() {
            match tail[i] {
                "-p" => {
                    i += 1;
                    let spec = tail.get(i).ok_or_else(|| no_form(self.all))?;
                    parents.push(Self::commit_of(index_of(self), &repo, spec)?);
                }
                "-m" => {
                    i += 1;
                    messages.push(*tail.get(i).ok_or_else(|| no_form(self.all))?);
                }
                other if !other.starts_with('-') && tree.is_none() => {
                    tree = Some(Self::resolve(index_of(self), &repo, other)?);
                }
                _ => return self.unsupported(),
            }
            i += 1;
        }
        let tree = tree.ok_or_else(|| no_form(self.all))?;
        let message = cleanup(&messages.join("\n\n"));
        Ok(self
            .write_commit(&repo, tree, parents, &message, None)?
            .to_string())
    }

    // ------------------------------------------------------ moving HEAD

    /// `checkout`'s argv: the branch it creates (and whether `-B` forces it),
    /// `--detach`, the paths after `--`, and the positionals.
    fn checkout_args(&self, tail: &[&str]) -> R<CheckoutArgs> {
        let args = unclustered(tail);
        let mut parsed = CheckoutArgs::default();
        let mut i = 0;
        while i < args.len() {
            let arg = args[i].as_str();
            if let Some(list) = parsed.paths.as_mut() {
                list.push(arg.to_owned());
                i += 1;
                continue;
            }
            match arg {
                "-q" | "--quiet" => {}
                "--detach" => parsed.detach = true,
                "-b" | "-B" => {
                    i += 1;
                    let name = args.get(i).cloned().ok_or_else(|| no_form(self.all))?;
                    parsed.create = Some((name, arg == "-B"));
                }
                "--" => parsed.paths = Some(Vec::new()),
                other if other.starts_with('-') && other != "-" => return self.unsupported(),
                other => parsed.positional.push(other.to_owned()),
            }
            i += 1;
        }
        Ok(parsed)
    }

    fn checkout(&self, tail: &[&str]) -> R<String> {
        let CheckoutArgs {
            create,
            detach,
            paths,
            positional,
        } = self.checkout_args(tail)?;
        let repo = self.open()?;
        if let Some(paths) = paths {
            if !positional.is_empty() || create.is_some() || detach {
                return self.unsupported();
            }
            return self.restore(&repo, &paths);
        }
        let from_tree = Self::head_tree(&repo)?;
        let from_name = Self::head_branch(&repo)
            .filter(|n| Self::ref_id(&repo, n).is_some())
            .map_or_else(
                || Self::head_id(&repo).map_or_default(|id| id.to_string()),
                |n| Self::short_name(&n).to_owned(),
            );
        if let Some((name, force)) = create {
            let start = match positional.as_slice() {
                [] => Self::head_id(&repo),
                [start] => Some(Self::commit_of(index_of(self), &repo, start)?),
                _ => return self.unsupported(),
            };
            let full = format!("refs/heads/{name}");
            if !force && Self::ref_id(&repo, &full).is_some() {
                return Err(format!("fatal: a branch named '{name}' already exists"));
            }
            let why = format!("checkout: moving from {from_name} to {name}");
            if let Some(start) = start {
                let to_tree = Self::tree_of(&repo, start)?;
                switch_tree(index_of(self), &repo, from_tree, to_tree, false)?;
                Self::point(&repo, &full, start, "branch: Created from HEAD")?;
            }
            Self::attach(&repo, &full, &why)?;
            return Ok(String::new());
        }
        let target = match positional.as_slice() {
            [] if detach => "HEAD".to_owned(),
            [one] if one == "-" => previous_branch(&repo).ok_or("error: no previous branch")?,
            [one] => one.clone(),
            _ => return self.unsupported(),
        };
        let branch = format!("refs/heads/{target}");
        if !detach && let Some(tip) = Self::ref_id(&repo, &branch) {
            switch_tree(
                index_of(self),
                &repo,
                from_tree,
                Self::tree_of(&repo, tip)?,
                false,
            )?;
            Self::attach(
                &repo,
                &branch,
                &format!("checkout: moving from {from_name} to {target}"),
            )?;
            return Ok(String::new());
        }
        if !detach && let Some(tip) = Self::ref_id(&repo, &format!("refs/remotes/origin/{target}"))
        {
            switch_tree(
                index_of(self),
                &repo,
                from_tree,
                Self::tree_of(&repo, tip)?,
                false,
            )?;
            Self::point(&repo, &branch, tip, "branch: Created from origin")?;
            let file = Self::config_file(&repo);
            config_edit(&file, &format!("branch.{target}.remote"), Some("origin"))?;
            config_edit(&file, &format!("branch.{target}.merge"), Some(&branch))?;
            Self::attach(
                &repo,
                &branch,
                &format!("checkout: moving from {from_name} to {target}"),
            )?;
            return Ok(String::new());
        }
        let commit = Self::commit_of(index_of(self), &repo, &target)?;
        switch_tree(
            index_of(self),
            &repo,
            from_tree,
            Self::tree_of(&repo, commit)?,
            false,
        )?;
        Self::set_ref(
            &repo,
            "HEAD",
            gix::refs::Target::Object(commit),
            false,
            &format!("checkout: moving from {from_name} to {commit}"),
        )?;
        Ok(String::new())
    }

    /// `checkout -- <paths>`: the index's bytes back onto disk.
    fn restore(&self, repo: &Repository, paths: &[String]) -> R<String> {
        let workdir = repo.workdir().ok_or("checkout: bare")?.to_path_buf();
        let mut index = staged(index_of(self), repo)?;
        for path in paths {
            let spec = self.spec(repo, path);
            let hits: Vec<BString> = index.keys().filter(|p| covers(&spec, p)).cloned().collect();
            if hits.is_empty() {
                return Err(format!(
                    "error: pathspec '{spec}' did not match any file(s) known to git"
                ));
            }
            for hit in hits {
                if let Some(entry) = index.get_mut(&hit) {
                    let full = workdir.join(hit.to_str_lossy().as_ref());
                    materialise(repo, &full, entry.0, entry.1)?;
                    entry.2 = stat_of(&full);
                }
            }
        }
        write_staged(index_of(self), repo, &index)?;
        Ok(String::new())
    }

    fn reset(&self, tail: &[&str]) -> R<String> {
        let mut mode = "--mixed";
        let mut target = None;
        for arg in tail {
            match *arg {
                "-q" | "--quiet" => {}
                "--hard" | "--soft" | "--mixed" => mode = arg,
                other if !other.starts_with('-') && target.is_none() => target = Some(other),
                _ => return self.unsupported(),
            }
        }
        let repo = self.open()?;
        let spec = target.unwrap_or("HEAD");
        let to = Self::commit_of(index_of(self), &repo, spec)?;
        let to_tree = Self::tree_of(&repo, to)?;
        let why = format!("reset: moving to {spec}");
        match mode {
            "--soft" => Self::point(&repo, "HEAD", to, &why)?,
            "--hard" => {
                let from = Self::head_tree(&repo)?;
                Self::point(&repo, "HEAD", to, &why)?;
                switch_tree(index_of(self), &repo, from, to_tree, true)?;
            }
            _ => {
                Self::point(&repo, "HEAD", to, &why)?;
                let old = staged(index_of(self), &repo)?;
                let mut index = Staged::new();
                for (path, (kind, id)) in flatten(&repo, to_tree)? {
                    let stat = old
                        .get(&path)
                        .filter(|(_, held, _)| *held == id)
                        .map_or_default(|(_, _, st)| *st);
                    index.insert(path, (mode_of(kind), id, stat));
                }
                write_staged(index_of(self), &repo, &index)?;
            }
        }
        Ok(String::new())
    }

    fn branch(&self, tail: &[&str]) -> R<String> {
        let args = unclustered(tail);
        let mut force = false;
        let mut op = None;
        let mut positional: Vec<String> = Vec::new();
        for arg in &args {
            match arg.as_str() {
                "-q" | "--quiet" => {}
                "-f" | "--force" => force = true,
                "-M" => {
                    op = Some("move");
                    force = true;
                }
                "-m" => op = Some("move"),
                "-D" | "-d" => op = Some("delete"),
                "--show-current" => op = Some("show"),
                other if other.starts_with('-') => return self.unsupported(),
                other => positional.push(other.to_owned()),
            }
        }
        let repo = self.open()?;
        let current = Self::head_branch(&repo);
        match (op, positional.as_slice()) {
            (Some("show"), []) => Ok(current
                .as_deref()
                .and_then(|n| n.strip_prefix("refs/heads/"))
                .unwrap_or_default()
                .to_owned()),
            (Some("delete"), names) if !names.is_empty() => {
                for name in names {
                    let full = format!("refs/heads/{name}");
                    if current.as_deref() == Some(full.as_str()) {
                        return Err(format!("error: cannot delete branch '{name}' checked out"));
                    }
                    if Self::ref_id(&repo, &full).is_none() {
                        return Err(format!("error: branch '{name}' not found"));
                    }
                    Self::drop_ref(&repo, &full)?;
                }
                Ok(String::new())
            }
            (Some("move"), names) if names.len() == 1 || names.len() == 2 => {
                let (old, new) = if names.len() == 2 {
                    (
                        format!("refs/heads/{}", names[0]),
                        format!("refs/heads/{}", names[1]),
                    )
                } else {
                    (
                        current.clone().ok_or("fatal: HEAD is detached")?,
                        format!("refs/heads/{}", names[0]),
                    )
                };
                if !force && old != new && Self::ref_id(&repo, &new).is_some() {
                    return Err(format!("fatal: a branch named '{new}' already exists"));
                }
                if let Some(tip) = Self::ref_id(&repo, &old) {
                    Self::point(&repo, &new, tip, "branch: renamed")?;
                    if old != new {
                        Self::drop_ref(&repo, &old)?;
                    }
                } else if current.as_deref() != Some(old.as_str()) {
                    return Err(format!("error: no branch named '{old}'"));
                }
                if current.as_deref() == Some(old.as_str()) {
                    Self::attach(&repo, &new, "branch: renamed")?;
                }
                Ok(String::new())
            }
            (None, [name] | [name, _]) => {
                let full = format!("refs/heads/{name}");
                let start = match positional.get(1) {
                    Some(start) => Self::commit_of(index_of(self), &repo, start)?,
                    None => Self::head_id(&repo).ok_or("fatal: not a valid object name: 'HEAD'")?,
                };
                if Self::ref_id(&repo, &full).is_some() {
                    if !force {
                        return Err(format!("fatal: a branch named '{name}' already exists"));
                    }
                    if current.as_deref() == Some(full.as_str()) {
                        return Err(format!(
                            "fatal: cannot force update the branch '{name}' used by worktree"
                        ));
                    }
                }
                Self::point(&repo, &full, start, "branch: Created")?;
                Ok(String::new())
            }
            _ => self.unsupported(),
        }
    }

    fn tag(&self, tail: &[&str]) -> R<String> {
        let repo = self.open()?;
        let mut annotate = false;
        let mut message = None;
        let mut list = tail.is_empty();
        let mut delete = false;
        let mut positional = Vec::new();
        let mut i = 0;
        while i < tail.len() {
            match tail[i] {
                "-a" => annotate = true,
                "-m" => {
                    i += 1;
                    message = tail.get(i).copied();
                    annotate = true;
                }
                "-d" => delete = true,
                "-l" | "--list" => list = true,
                other if other.starts_with('-') => return self.unsupported(),
                other => positional.push(other),
            }
            i += 1;
        }
        if list {
            let pattern = match positional.as_slice() {
                [] => None,
                [one] => Some(glob(one, false)?),
                _ => return self.unsupported(),
            };
            let names: Vec<String> = Self::all_refs(&repo)?
                .into_keys()
                .filter_map(|n| n.strip_prefix("refs/tags/").map(str::to_owned))
                .filter(|n| pattern.as_ref().is_none_or(|g| g.is_match(n)))
                .collect();
            return Ok(names.join("\n"));
        }
        if delete {
            for name in positional {
                let full = format!("refs/tags/{name}");
                if Self::ref_id(&repo, &full).is_none() {
                    return Err(format!("error: tag '{name}' not found."));
                }
                Self::drop_ref(&repo, &full)?;
            }
            return Ok(String::new());
        }
        let (name, target) = match positional.as_slice() {
            [name] => (*name, Self::head_id(&repo).ok_or("fatal: HEAD is unborn")?),
            [name, rev] => (*name, Self::resolve(index_of(self), &repo, rev)?),
            _ => return self.unsupported(),
        };
        let full = format!("refs/tags/{name}");
        if Self::ref_id(&repo, &full).is_some() {
            return Err(format!("fatal: tag '{name}' already exists"));
        }
        if annotate {
            let message = cleanup(message.ok_or_else(|| no_form(self.all))?);
            let tagger = Self::who(&repo)?;
            let mut buf = gix::date::parse::TimeBuf::default();
            let kind = repo.find_object(target).map_err(s)?.kind;
            repo.tag(
                name,
                target,
                kind,
                Some(tagger.to_ref(&mut buf)),
                message,
                PreviousValue::MustNotExist,
            )
            .map_err(s)?;
        } else {
            Self::point(&repo, &full, target, "tag")?;
        }
        Ok(String::new())
    }

    fn update_ref(&self, tail: &[&str]) -> R<String> {
        let repo = self.open()?;
        match tail {
            ["-d", name] | ["-d", name, _] => {
                Self::drop_ref(&repo, name)?;
            }
            [name, value] | [name, value, _] if !name.starts_with('-') => {
                let id = Self::resolve(index_of(self), &repo, value)?;
                Self::point(&repo, name, id, "update-ref")?;
            }
            _ => return self.unsupported(),
        }
        Ok(String::new())
    }

    fn symbolic_ref(&self, tail: &[&str]) -> R<String> {
        let repo = self.open()?;
        let mut short = false;
        let mut positional = Vec::new();
        for arg in tail {
            match *arg {
                "-q" | "--quiet" => {}
                "--short" => short = true,
                other if other.starts_with('-') => return self.unsupported(),
                other => positional.push(other),
            }
        }
        match positional.as_slice() {
            [name, target] => {
                Self::set_ref(
                    &repo,
                    name,
                    gix::refs::Target::Symbolic((*target).try_into().map_err(s)?),
                    false,
                    "symbolic-ref",
                )?;
                Ok(String::new())
            }
            [name] => {
                let reference = repo
                    .find_reference(*name)
                    .map_err(|err| format!("fatal: no such ref {name}: {err}"))?;
                match reference.target() {
                    gix::refs::TargetRef::Symbolic(to) => {
                        let full = to.as_bstr().to_string();
                        Ok(if short {
                            Self::short_name(&full).to_owned()
                        } else {
                            full
                        })
                    }
                    gix::refs::TargetRef::Object(_) => {
                        Err(format!("fatal: ref {name} is not a symbolic ref"))
                    }
                }
            }
            _ => self.unsupported(),
        }
    }

    // --------------------------------------------------------------- reads

    fn rev_parse(&self, tail: &[&str]) -> R<String> {
        let repo = self.open()?;
        let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let at_top = repo
            .workdir()
            .is_some_and(|top| canon(top) == canon(&self.dir));
        let mut out = Vec::new();
        let mut abbrev = false;
        for arg in tail {
            match *arg {
                "--verify" | "--quiet" | "-q" => {}
                "--abbrev-ref" => abbrev = true,
                "--absolute-git-dir" => out.push(canon(repo.git_dir()).display().to_string()),
                "--git-dir" => out.push(
                    if at_top
                        && repo
                            .workdir()
                            .is_some_and(|t| t.join(".git") == repo.git_dir())
                    {
                        ".git".to_owned()
                    } else {
                        canon(repo.git_dir()).display().to_string()
                    },
                ),
                "--git-common-dir" => out.push(
                    if at_top
                        && repo
                            .workdir()
                            .is_some_and(|t| t.join(".git") == repo.common_dir())
                    {
                        ".git".to_owned()
                    } else {
                        canon(repo.common_dir()).display().to_string()
                    },
                ),
                "--show-toplevel" => out.push(
                    canon(
                        repo.workdir()
                            .ok_or("fatal: this operation must be run in a work tree")?,
                    )
                    .display()
                    .to_string(),
                ),
                "--is-inside-work-tree" => out.push(repo.workdir().is_some().to_string()),
                "--is-shallow-repository" => {
                    let shallow =
                        batten::fsio::stream::source_bytes(repo.common_dir().join("shallow"))
                            .is_ok_and(|body| !body.is_empty());
                    out.push(shallow.to_string());
                }
                other if other.starts_with('-') => return self.unsupported(),
                spec if abbrev => {
                    if spec == "HEAD" {
                        out.push(Self::head_branch(&repo).map_or_else(
                            || "HEAD".to_owned(),
                            |n| Self::short_name(&n).to_owned(),
                        ));
                    } else {
                        let reference = repo.find_reference(spec).map_err(s)?;
                        out.push(
                            Self::short_name(&reference.name().as_bstr().to_string()).to_owned(),
                        );
                    }
                }
                spec => out.push(Self::resolve(index_of(self), &repo, spec)?.to_string()),
            }
        }
        Ok(out.join("\n"))
    }

    /// The commits `spec` (a rev or an `a..b` range) names, newest first.
    fn walk(index_file: Option<&Path>, repo: &Repository, specs: &[&str]) -> R<Vec<ObjectId>> {
        let mut tips = Vec::new();
        let mut hidden = Vec::new();
        for spec in specs {
            if let Some((from, to)) = spec.split_once("..") {
                hidden.push(Self::commit_of(
                    index_file,
                    repo,
                    if from.is_empty() { "HEAD" } else { from },
                )?);
                tips.push(Self::commit_of(
                    index_file,
                    repo,
                    if to.is_empty() { "HEAD" } else { to },
                )?);
            } else if let Some(hide) = spec.strip_prefix('^') {
                hidden.push(Self::commit_of(index_file, repo, hide)?);
            } else {
                tips.push(Self::commit_of(index_file, repo, spec)?);
            }
        }
        if tips.is_empty() {
            tips.push(Self::head_id(repo).ok_or("fatal: HEAD is unborn")?);
        }
        let walk = repo
            .rev_walk(tips)
            .with_hidden(hidden)
            .sorting(gix::revision::walk::Sorting::ByCommitTime(
                gix::traverse::commit::simple::CommitTimeOrder::default(),
            ))
            .all()
            .map_err(s)?;
        let mut out = Vec::new();
        for info in walk {
            out.push(info.map_err(s)?.id);
        }
        Ok(out)
    }

    fn rev_list(&self, tail: &[&str]) -> R<String> {
        let repo = self.open()?;
        let (mut parents, mut no_merges, mut limit) = (false, false, usize::MAX);
        let mut specs = Vec::new();
        let mut i = 0;
        while i < tail.len() {
            match tail[i] {
                "--parents" => parents = true,
                "--no-merges" => no_merges = true,
                "-n" => {
                    i += 1;
                    limit = tail
                        .get(i)
                        .and_then(|n| n.parse().ok())
                        .ok_or_else(|| no_form(self.all))?;
                }
                other if other.starts_with('-') => return self.unsupported(),
                other => specs.push(other),
            }
            i += 1;
        }
        let mut lines = Vec::new();
        for id in Self::walk(index_of(self), &repo, &specs)? {
            let commit = repo.find_commit(id).map_err(s)?;
            let ps: Vec<ObjectId> = commit.parent_ids().map(gix::Id::detach).collect();
            if no_merges && ps.len() > 1 {
                continue;
            }
            if lines.len() == limit {
                break;
            }
            let mut line = id.to_string();
            if parents {
                for p in ps {
                    line.push(' ');
                    line.push_str(&p.to_string());
                }
            }
            lines.push(line);
        }
        Ok(lines.join("\n"))
    }

    fn merge_base(&self, tail: &[&str]) -> R<String> {
        // `--is-ancestor A B`: git's answer is its exit status alone, so a
        // non-ancestor is the `Err` a caller reads as a failing status.
        if let ["--is-ancestor", a, b] = tail {
            let repo = self.open()?;
            let (a, b) = (
                Self::commit_of(index_of(self), &repo, a)?,
                Self::commit_of(index_of(self), &repo, b)?,
            );
            let base = repo.merge_base(a, b).map_err(s)?;
            return if base.is_some_and(|base| base.detach() == a) {
                Ok(String::new())
            } else {
                Err(String::from("not an ancestor"))
            };
        }
        let [a, b] = tail else {
            return self.unsupported();
        };
        let repo = self.open()?;
        let (a, b) = (
            Self::commit_of(index_of(self), &repo, a)?,
            Self::commit_of(index_of(self), &repo, b)?,
        );
        repo.merge_base(a, b)
            .map_err(s)?
            .map(|base| base.to_string())
            .ok_or_else(|| String::from("no merge base"))
    }

    fn for_each_ref(&self, tail: &[&str]) -> R<String> {
        let repo = self.open()?;
        let mut format = "%(objectname) %(objecttype)\t%(refname)".to_owned();
        let mut patterns = Vec::new();
        for arg in tail {
            if let Some(f) = arg.strip_prefix("--format=") {
                f.clone_into(&mut format);
            } else if *arg == "--sort=refname" {
                // git's own order: the refs below are listed by full name.
            } else if arg.starts_with('-') {
                return self.unsupported();
            } else {
                patterns.push(*arg);
            }
        }
        let mut lines = Vec::new();
        // A BTreeMap: already in full-name order, which `--sort=refname` asks.
        for (name, id) in Self::all_refs(&repo)? {
            let hit = patterns.is_empty()
                || patterns.iter().any(|p| {
                    name == *p
                        || (p.ends_with('/') && name.starts_with(p))
                        || name.starts_with(&format!("{p}/"))
                        || (p.contains(['*', '?', '['])
                            && glob(p, true).is_ok_and(|g| g.is_match(&name)))
                });
            if !hit {
                continue;
            }
            let object = repo.find_object(id).map_err(s)?;
            let kind = object.kind.to_string();
            // `creatordate` is the tagger's date for an annotated tag and the
            // committer's for anything that peels to a commit.
            let created = if format.contains("%(creatordate:unix)") {
                let seconds = match object.kind {
                    gix::object::Kind::Tag => object
                        .into_tag()
                        .tagger()
                        .map_err(s)?
                        .map(|who| who.seconds()),
                    _ => Some(
                        object
                            .peel_to_commit()
                            .map_err(s)?
                            .committer()
                            .map_err(s)?
                            .seconds(),
                    ),
                };
                seconds.map_or_else(String::new, |at| at.to_string())
            } else {
                String::new()
            };
            lines.push(
                format
                    .replace("%(creatordate:unix)", &created)
                    .replace("%(refname:short)", Self::short_name(&name))
                    .replace("%(refname)", &name)
                    .replace("%(objectname)", &id.to_string())
                    .replace("%(objecttype)", &kind),
            );
        }
        Ok(lines.join("\n"))
    }

    fn ls_tree(&self, tail: &[&str]) -> R<String> {
        let repo = self.open()?;
        let (mut name_only, mut recursive) = (false, false);
        let mut target = None;
        for arg in tail {
            match *arg {
                "-r" => recursive = true,
                "--name-only" => name_only = true,
                other if !other.starts_with('-') && target.is_none() => target = Some(other),
                _ => return self.unsupported(),
            }
        }
        if !recursive {
            return self.unsupported();
        }
        let id = Self::resolve(
            index_of(self),
            &repo,
            target.ok_or_else(|| no_form(self.all))?,
        )?;
        let tree = match repo.find_object(id).map_err(s)?.kind {
            gix::objs::Kind::Tree => id,
            _ => Self::tree_of(&repo, Self::peel_commit(&repo, id)?)?,
        };
        let quote = self.config_bool(&repo, "core.quotePath", true);
        let lines: Vec<String> = flatten(&repo, tree)?
            .into_iter()
            .map(|(path, (kind, id))| {
                let path = quoted(&path, quote);
                if name_only {
                    path
                } else {
                    let ty = if kind == EntryKind::Commit {
                        "commit"
                    } else {
                        "blob"
                    };
                    format!("{} {ty} {id}\t{path}", octal(kind))
                }
            })
            .collect();
        Ok(lines.join("\n"))
    }

    fn ls_files(&self, tail: &[&str]) -> R<String> {
        let repo = self.open()?;
        let (mut nul, mut stage) = (false, false);
        let (mut others, mut standard) = (false, false);
        let mut specs = Vec::new();
        for arg in tail {
            match *arg {
                "-z" => nul = true,
                "-s" | "--stage" => stage = true,
                "-o" | "--others" => others = true,
                "--exclude-standard" => standard = true,
                "--" => {}
                other if other.starts_with('-') => return self.unsupported(),
                other => specs.push(self.spec(&repo, other)),
            }
        }
        // `--others` lists what the index does not hold, ignored files too
        // unless `--exclude-standard` applies the excludes.
        if (standard && !others) || (others && stage) {
            return self.unsupported();
        }
        let prefix = self.prefix(&repo);
        let quote = self.config_bool(&repo, "core.quotePath", true) && !nul;
        let mut out = String::new();
        let index = staged(index_of(self), &repo)?;
        let listed: Staged = if others {
            let workdir = repo.workdir().ok_or("ls-files: bare")?.to_path_buf();
            walk_with(&repo, &workdir, &index, standard)?
                .into_iter()
                .filter(|path| !index.contains_key(path))
                .map(|path| (path, (Mode::FILE, INTENT, Stat::default())))
                .collect()
        } else {
            index
        };
        for (path, (mode, id, _)) in listed {
            // The stage line shows an intent-to-add entry as git stores it.
            let id = if id == INTENT {
                ObjectId::empty_blob(repo.object_hash())
            } else {
                id
            };
            if !prefix.is_empty() && !path.starts_with(prefix.as_bytes()) {
                continue;
            }
            if !specs.is_empty() && !specs.iter().any(|spec| matches_spec(spec, &path)) {
                continue;
            }
            let shown = BString::from(&path[prefix.len()..]);
            let shown = if nul {
                shown.to_str_lossy().into_owned()
            } else {
                quoted(&shown, quote)
            };
            if stage {
                let _ = write!(out, "{:06o} {id} 0\t{shown}", mode.bits());
            } else {
                out.push_str(&shown);
            }
            out.push(if nul { '\0' } else { '\n' });
        }
        Ok(out)
    }

    fn status(&self, tail: &[&str]) -> R<String> {
        if !matches!(tail, ["--porcelain" | "--short" | "-s"]) {
            return self.unsupported();
        }
        let repo = self.open()?;
        let workdir = repo
            .workdir()
            .ok_or("fatal: this operation must be run in a work tree")?
            .to_path_buf();
        let quote = self.config_bool(&repo, "core.quotePath", true);
        let filemode = self.config_bool(&repo, "core.filemode", true);
        let head = flatten(&repo, Self::head_tree(&repo)?)?;
        let index = staged(index_of(self), &repo)?;
        let mut rows: BTreeMap<BString, (char, char, Option<BString>)> = BTreeMap::new();
        // An intent-to-add entry has nothing staged: it is not in the index
        // column, and the work tree column reads it as added.
        let staged_flat: Flat = index
            .iter()
            .filter(|(_, (_, id, _))| *id != INTENT)
            .map(|(p, (m, id, _))| (p.clone(), (kind_of(*m), *id)))
            .collect();
        for (path, x) in changes(&head, &staged_flat) {
            rows.insert(path, (x, ' ', None));
        }
        // Exact renames among the staged changes.
        let added: Vec<BString> = rows
            .iter()
            .filter(|(_, r)| r.0 == 'A')
            .map(|(p, _)| p.clone())
            .collect();
        for path in added {
            let id = staged_flat[&path].1;
            let gone = rows
                .iter()
                .find(|(p, r)| r.0 == 'D' && head.get(*p).is_some_and(|(_, old)| *old == id))
                .map(|(p, _)| p.clone());
            if let Some(gone) = gone {
                rows.remove(&gone);
                rows.insert(path, ('R', ' ', Some(gone)));
            }
        }
        for (path, (mode, id, _)) in &index {
            let full = workdir.join(path.to_str_lossy().as_ref());
            if *id == INTENT {
                rows.entry(path.clone()).or_insert((' ', ' ', None)).1 = 'A';
                continue;
            }
            // A GITLINK IS MODIFIED WHEN ITS CHECKOUT'S HEAD MOVED, as git
            // reads it: the entry names a commit in the nested repository,
            // never the bytes of a file.
            if *mode == Mode::COMMIT {
                let head = gix::open(&full)
                    .ok()
                    .and_then(|nested| nested.head_id().ok().map(gix::Id::detach));
                if head != Some(*id) {
                    rows.entry(path.clone()).or_insert((' ', 'M', None)).1 = 'M';
                }
                continue;
            }
            let y = match on_disk(&full, *mode, filemode) {
                None => 'D',
                Some((m, body)) => {
                    let now =
                        gix::objs::compute_hash(repo.object_hash(), gix::objs::Kind::Blob, &body)
                            .map_err(s)?;
                    if now != *id || (m != *mode && *mode != Mode::COMMIT) {
                        'M'
                    } else {
                        ' '
                    }
                }
            };
            if y != ' ' {
                rows.entry(path.clone()).or_insert((' ', ' ', None)).1 = y;
            }
        }
        let mut lines: Vec<String> = rows
            .into_iter()
            .map(|(path, (x, y, from))| match from {
                Some(from) => format!(
                    "{x}{y} {} -> {}",
                    quoted(&from, quote),
                    quoted(&path, quote)
                ),
                None => format!("{x}{y} {}", quoted(&path, quote)),
            })
            .collect();
        let mut untracked = BTreeSet::new();
        for path in walk(&repo, &workdir, &index)? {
            if index.contains_key(&path) {
                continue;
            }
            let mut shown = path.clone();
            let mut at = 0;
            while let Some(slash) = path[at..].find_byte(b'/') {
                let dir = &path[..=at + slash];
                if !index.keys().any(|p| p.starts_with(dir)) {
                    shown = BString::from(dir);
                    break;
                }
                at += slash + 1;
            }
            untracked.insert(shown);
        }
        lines.extend(untracked.iter().map(|p| format!("?? {}", quoted(p, quote))));
        Ok(lines.join("\n"))
    }

    fn diff(&self, tail: &[&str]) -> R<String> {
        let repo = self.open()?;
        let mut cached = false;
        let mut revs = Vec::new();
        let mut specs: Option<Vec<String>> = None;
        for arg in tail {
            if let Some(list) = specs.as_mut() {
                list.push(self.spec(&repo, arg));
                continue;
            }
            match *arg {
                "--name-only" => {}
                "--cached" | "--staged" => cached = true,
                "--" => specs = Some(Vec::new()),
                other if other.starts_with('-') => return self.unsupported(),
                other => revs.push(other),
            }
        }
        if !tail.contains(&"--name-only") {
            return self.unsupported();
        }
        let index = staged(index_of(self), &repo)?;
        let staged_flat: Flat = index
            .iter()
            .map(|(p, (m, id, _))| (p.clone(), (kind_of(*m), *id)))
            .collect();
        let (before, after) = match (cached, revs.as_slice()) {
            (false, []) => {
                let workdir = repo.workdir().ok_or("diff: bare")?.to_path_buf();
                let filemode = self.config_bool(&repo, "core.filemode", true);
                let mut now = Flat::new();
                for (path, (mode, _, _)) in &index {
                    let full = workdir.join(path.to_str_lossy().as_ref());
                    if let Some((m, body)) = on_disk(&full, *mode, filemode) {
                        let id = gix::objs::compute_hash(
                            repo.object_hash(),
                            gix::objs::Kind::Blob,
                            &body,
                        )
                        .map_err(s)?;
                        now.insert(path.clone(), (kind_of(m), id));
                    }
                }
                (staged_flat, now)
            }
            // An intent-to-add entry stages nothing, so `--cached` never names it.
            (true, []) => (
                flatten(&repo, Self::head_tree(&repo)?)?,
                staged_flat
                    .into_iter()
                    .filter(|(_, (_, id))| *id != INTENT)
                    .collect(),
            ),
            (false, [a, b]) => (
                flatten(
                    &repo,
                    Self::tree_of(&repo, Self::commit_of(index_of(self), &repo, a)?)?,
                )?,
                flatten(
                    &repo,
                    Self::tree_of(&repo, Self::commit_of(index_of(self), &repo, b)?)?,
                )?,
            ),
            _ => return self.unsupported(),
        };
        let quote = self.config_bool(&repo, "core.quotePath", true);
        let specs = specs.unwrap_or_default();
        Ok(names_changed(&before, &after)
            .into_iter()
            .filter(|p| specs.is_empty() || specs.iter().any(|spec| matches_spec(spec, p)))
            .map(|p| quoted(&p, quote))
            .collect::<Vec<_>>()
            .join("\n"))
    }

    fn log(&self, tail: &[&str]) -> R<String> {
        let repo = self.open()?;
        let mut limit = usize::MAX;
        let mut format = None;
        let mut specs = Vec::new();
        let mut i = 0;
        while i < tail.len() {
            match tail[i] {
                "-n" => {
                    i += 1;
                    limit = tail
                        .get(i)
                        .and_then(|n| n.parse().ok())
                        .ok_or_else(|| no_form(self.all))?;
                }
                other
                    if other.starts_with("--format=") || other.starts_with("--pretty=format:") =>
                {
                    format = Some(other.split_once(['=', ':']).map_or_default(|x| x.1));
                    if other.starts_with("--pretty=format:") {
                        format = other.strip_prefix("--pretty=format:");
                    }
                }
                other if other.starts_with('-') && other[1..].parse::<usize>().is_ok() => {
                    limit = other[1..].parse().map_err(s)?;
                }
                other if other.starts_with('-') => return self.unsupported(),
                other => specs.push(other),
            }
            i += 1;
        }
        let format = format.ok_or_else(|| no_form(self.all))?;
        let mut out = String::new();
        for id in Self::walk(index_of(self), &repo, &specs)?
            .into_iter()
            .take(limit)
        {
            out.push_str(&render(&repo, id, format)?);
            out.push('\n');
        }
        Ok(out)
    }

    fn show(&self, tail: &[&str]) -> R<String> {
        let repo = self.open()?;
        match tail {
            // The committer's time in seconds, as `%ct` prints it.
            ["-s", "--format=%ct", rev] => {
                let commit = Self::commit_of(index_of(self), &repo, rev)?;
                let found = repo.find_commit(commit).map_err(s)?;
                Ok(found.committer().map_err(s)?.seconds().to_string())
            }
            ["--name-only", "--format=", rev] => {
                let commit = Self::commit_of(index_of(self), &repo, rev)?;
                let found = repo.find_commit(commit).map_err(s)?;
                let parent = found.parent_ids().next().map(gix::Id::detach);
                let before = match parent {
                    Some(p) => flatten(&repo, Self::tree_of(&repo, p)?)?,
                    None => Flat::new(),
                };
                let after = flatten(&repo, Self::tree_of(&repo, commit)?)?;
                let quote = self.config_bool(&repo, "core.quotePath", true);
                Ok(names_changed(&before, &after)
                    .iter()
                    .map(|p| quoted(p, quote))
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
            [spec] => {
                let id = Self::resolve(index_of(self), &repo, spec)?;
                let object = repo.find_object(id).map_err(s)?;
                if object.kind != gix::objs::Kind::Blob {
                    return self.unsupported();
                }
                Ok(object.data.to_str_lossy().into_owned())
            }
            _ => self.unsupported(),
        }
    }

    fn describe(&self, tail: &[&str]) -> R<String> {
        let ["--abbrev=0", "--tags", rev] = tail else {
            return self.unsupported();
        };
        let repo = self.open()?;
        let mut tagged: BTreeMap<ObjectId, Vec<String>> = BTreeMap::new();
        for (name, id) in Self::all_refs(&repo)? {
            if let Some(tag) = name.strip_prefix("refs/tags/")
                && let Ok(commit) = Self::peel_commit(&repo, id)
            {
                tagged.entry(commit).or_default().push(tag.to_owned());
            }
        }
        for id in Self::walk(index_of(self), &repo, &[rev])? {
            if let Some(names) = tagged.get(&id) {
                return Ok(names.iter().max().cloned().unwrap_or_default());
            }
        }
        Err("fatal: No names found, cannot describe anything.".to_owned())
    }

    fn grep(&self, tail: &[&str]) -> R<String> {
        let ["-lE", pattern] = tail else {
            return self.unsupported();
        };
        let repo = self.open()?;
        let workdir = repo.workdir().ok_or("grep: bare")?.to_path_buf();
        let regex = regex::bytes::Regex::new(&format!("(?m){pattern}")).map_err(s)?;
        let mut hits = Vec::new();
        for path in staged(index_of(self), &repo)?.keys() {
            let full = workdir.join(path.to_str_lossy().as_ref());
            if let Ok(body) = batten::fsio::stream::source_bytes(&full)
                && regex.is_match(&body)
            {
                hits.push(path.to_str_lossy().into_owned());
            }
        }
        if hits.is_empty() {
            return Err("grep: no match".to_owned());
        }
        Ok(hits.join("\n"))
    }

    fn count_objects(&self, tail: &[&str]) -> R<String> {
        if tail != ["-v"] {
            return self.unsupported();
        }
        let repo = self.open()?;
        let objects = repo.common_dir().join("objects");
        let (mut count, mut size) = (0u64, 0u64);
        for fan in std::fs::read_dir(&objects).map_err(s)?.flatten() {
            let name = fan.file_name();
            let name = name.to_string_lossy();
            if name.len() != 2 || !name.chars().all(|c| c.is_ascii_hexdigit()) {
                continue;
            }
            for object in std::fs::read_dir(fan.path()).map_err(s)?.flatten() {
                count += 1;
                size += object.metadata().map_or_default(|m| m.len());
            }
        }
        let (mut in_pack, mut packs, mut size_pack) = (0u64, 0u64, 0u64);
        if let Ok(dir) = std::fs::read_dir(objects.join("pack")) {
            for file in dir.flatten() {
                let path = file.path();
                match path.extension().and_then(|e| e.to_str()) {
                    Some("pack") => {
                        packs += 1;
                        size_pack += file.metadata().map_or_default(|m| m.len());
                    }
                    Some("idx") => {
                        let body = batten::fsio::stream::source_bytes(&path).map_err(s)?;
                        // v2: magic, version, then 256 big-endian fanout words.
                        let at = 8 + 255 * 4;
                        if let Some(word) = body.get(at..at + 4) {
                            in_pack +=
                                u64::from(u32::from_be_bytes([word[0], word[1], word[2], word[3]]));
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(format!(
            "count: {count}\nsize: {}\nin-pack: {in_pack}\npacks: {packs}\nsize-pack: {}\nprune-packable: 0\ngarbage: 0\nsize-garbage: 0\n",
            size / 1024,
            size_pack / 1024
        ))
    }

    // ------------------------------------------------- merges and replays

    /// Three-way merge of trees; `None` on a conflict.
    fn merge3(
        repo: &Repository,
        base: ObjectId,
        ours: ObjectId,
        theirs: ObjectId,
    ) -> R<Option<ObjectId>> {
        let options = repo.tree_merge_options().map_err(s)?;
        let mut outcome = repo
            .merge_trees(
                base,
                ours,
                theirs,
                gix::merge::blob::builtin_driver::text::Labels::default(),
                options,
            )
            .map_err(s)?;
        if outcome.has_unresolved_conflicts(gix::merge::tree::TreatAsUnresolved::git()) {
            // THE CONFLICTING PATHS, NAMED: a conflict that says which file it is
            // on is one a reader can judge without re-running the case.
            let paths: Vec<String> = outcome
                .conflicts
                .iter()
                .map(|conflict| conflict.ours.location().to_string())
                .collect();
            return Err(format!("conflicts on {}", paths.join(", ")));
        }
        Ok(Some(outcome.tree.write().map_err(s)?.detach()))
    }

    fn merge(&self, tail: &[&str]) -> R<String> {
        let (mut ff_only, mut no_ff, mut squash) = (false, false, false);
        let mut message = None;
        let mut target = None;
        let mut i = 0;
        while i < tail.len() {
            match tail[i] {
                "-q" | "--quiet" | "--no-edit" => {}
                "--ff-only" => ff_only = true,
                "--no-ff" => no_ff = true,
                "--squash" => squash = true,
                "-m" => {
                    i += 1;
                    message = tail.get(i).copied();
                }
                other if !other.starts_with('-') && target.is_none() => target = Some(other),
                _ => return self.unsupported(),
            }
            i += 1;
        }
        let target = target.ok_or_else(|| no_form(self.all))?;
        let repo = self.open()?;
        let head = Self::head_id(&repo).ok_or("fatal: HEAD is unborn")?;
        let theirs = Self::commit_of(index_of(self), &repo, target)?;
        if Self::is_ancestor(&repo, theirs, head) {
            return Ok("Already up to date.".to_owned()).map(|_| String::new());
        }
        let head_tree = Self::tree_of(&repo, head)?;
        if Self::is_ancestor(&repo, head, theirs) && !no_ff && !squash {
            let to_tree = Self::tree_of(&repo, theirs)?;
            switch_tree(index_of(self), &repo, head_tree, to_tree, false)?;
            Self::point(
                &repo,
                "HEAD",
                theirs,
                &format!("merge {target}: Fast-forward"),
            )?;
            return Ok(String::new());
        }
        if ff_only {
            return Err("fatal: Not possible to fast-forward, aborting.".to_owned());
        }
        let base = repo
            .merge_base(head, theirs)
            .map_err(s)?
            .ok_or_else(|| String::from("no merge base"))?
            .detach();
        let merged = Self::merge3(
            &repo,
            Self::tree_of(&repo, base)?,
            head_tree,
            Self::tree_of(&repo, theirs)?,
        )?
        .ok_or_else(|| {
            format!(
                "git_in: a merge that conflicts has no in-process form: `git {}`",
                self.all.join(" ")
            )
        })?;
        switch_tree(index_of(self), &repo, head_tree, merged, false)?;
        if squash {
            return Ok(String::new());
        }
        let message = if let Some(m) = message {
            cleanup(m)
        } else {
            let what = if Self::ref_id(&repo, &format!("refs/heads/{target}")).is_some() {
                format!("branch '{target}'")
            } else if Self::ref_id(&repo, &format!("refs/remotes/{target}")).is_some() {
                format!("remote-tracking branch '{target}'")
            } else if Self::ref_id(&repo, &format!("refs/tags/{target}")).is_some() {
                format!("tag '{target}'")
            } else {
                format!("commit '{theirs}'")
            };
            let into = Self::head_branch(&repo)
                .map(|n| Self::short_name(&n).to_owned())
                .filter(|n| {
                    Some(n.as_str()) != self.config_get(&repo, "init.defaultBranch").as_deref()
                })
                .map_or_default(|n| format!(" into {n}"));
            format!("Merge {what}{into}\n")
        };
        let id = self.write_commit(&repo, merged, vec![head, theirs], &message, None)?;
        Self::point(&repo, "HEAD", id, &format!("merge {target}: Merge made"))?;
        Ok(String::new())
    }

    /// Replay `commit` onto `onto` (a commit), answering the new commit, or
    /// `None` when it would be empty. A conflict is an `Err`.
    /// `onto..head`, oldest first, as git computes it: by REACHABILITY, never
    /// by date. A commit-time walk with `onto` hidden stopped hiding once it
    /// passed older-dated commits, so a target holding an imported history
    /// dated before the branch's commits leaked its own commits into the
    /// range, and the rebase replayed them onto themselves (D13: "conflicts
    /// on a.txt"). Each commit is placed after every parent in the range.
    fn upstream_range(repo: &Repository, head: ObjectId, onto: ObjectId) -> R<Vec<ObjectId>> {
        let reachable = |tip: ObjectId| -> R<BTreeSet<ObjectId>> {
            repo.rev_walk([tip])
                .all()
                .map_err(s)?
                .map(|info| info.map(|i| i.id).map_err(s))
                .collect()
        };
        let upstream = reachable(onto)?;
        let mut pending: Vec<ObjectId> = reachable(head)?
            .into_iter()
            .filter(|id| !upstream.contains(id))
            .collect();
        let mut placed: Vec<ObjectId> = Vec::with_capacity(pending.len());
        while !pending.is_empty() {
            let before = pending.len();
            let mut rest = Vec::new();
            for id in pending {
                let ready = repo.find_commit(id).map_err(s)?.parent_ids().all(|parent| {
                    upstream.contains(&parent.detach()) || placed.contains(&parent.detach())
                });
                if ready {
                    placed.push(id);
                } else {
                    rest.push(id);
                }
            }
            if rest.len() == before {
                return Err(String::from("rebase: the range has no topological order"));
            }
            pending = rest;
        }
        Ok(placed)
    }

    fn replay(&self, repo: &Repository, commit: ObjectId, onto: ObjectId) -> R<Option<ObjectId>> {
        let found = repo.find_commit(commit).map_err(s)?;
        let parents: Vec<ObjectId> = found.parent_ids().map(gix::Id::detach).collect();
        let base = match parents.as_slice() {
            [] => ObjectId::empty_tree(repo.object_hash()),
            [one] => Self::tree_of(repo, *one)?,
            _ => {
                return Err(format!(
                    "git_in: replaying the merge {commit} has no in-process form: `git {}`",
                    self.all.join(" ")
                ));
            }
        };
        let ours = Self::tree_of(repo, onto)?;
        let tree = Self::merge3(repo, base, ours, Self::tree_of(repo, commit)?)?.ok_or_else(|| {
            format!(
                "git_in: replaying {commit} conflicts, and a conflict has no in-process form: `git {}`",
                self.all.join(" ")
            )
        })?;
        if tree == ours {
            return Ok(None);
        }
        let mut replayed = found.decode().map_err(s)?.into_owned().map_err(s)?;
        replayed.tree = tree;
        replayed.parents = std::iter::once(onto).collect();
        replayed.committer = Self::who(repo)?;
        replayed.extra_headers.retain(|(key, _)| key != "gpgsig");
        if self.config_bool(repo, "commit.gpgsign", false) {
            return Err(format!(
                "git_in: a signed commit (`commit.gpgsign` set) has no in-process form: `git {}`",
                self.all.join(" ")
            ));
        }
        Ok(Some(repo.write_object(&replayed).map_err(s)?.detach()))
    }

    /// `git checkout -q --orphan <name>`: `HEAD` on an unborn branch, the index
    /// and the files kept.
    fn checkout_orphan(&self, name: &str) -> R<String> {
        let repo = self.open()?;
        let full = format!("refs/heads/{name}");
        if Self::ref_id(&repo, &full).is_some() {
            return Err(format!("fatal: a branch named '{name}' already exists"));
        }
        Self::attach(&repo, &full, "")?;
        Ok(String::new())
    }

    /// `git revert --no-edit <commit>`: that commit's change taken back out of
    /// `HEAD`'s tree, as a new commit saying so.
    fn revert(&self, tail: &[&str]) -> R<String> {
        let ["--no-edit", spec] = tail else {
            return self.unsupported();
        };
        let repo = self.open()?;
        let undone = Self::commit_of(index_of(self), &repo, spec)?;
        let found = repo.find_commit(undone).map_err(s)?;
        let parents: Vec<ObjectId> = found.parent_ids().map(gix::Id::detach).collect();
        let [parent] = parents.as_slice() else {
            return self.unsupported();
        };
        let head = Self::head_id(&repo).ok_or("fatal: HEAD is unborn")?;
        let ours = Self::tree_of(&repo, head)?;
        let tree = Self::merge3(
            &repo,
            Self::tree_of(&repo, undone)?,
            ours,
            Self::tree_of(&repo, *parent)?,
        )?
        .ok_or_else(|| no_form(self.all))?;
        let mut commit = found.decode().map_err(s)?.into_owned().map_err(s)?;
        let subject = found.message().map_err(s)?.summary().to_string();
        commit.message = format!("Revert \"{subject}\"\n\nThis reverts commit {undone}.\n").into();
        commit.tree = tree;
        commit.parents = std::iter::once(head).collect();
        commit.author = Self::who(&repo)?;
        commit.committer = Self::who(&repo)?;
        commit.extra_headers.retain(|(key, _)| key != "gpgsig");
        let made = repo.write_object(&commit).map_err(s)?.detach();
        switch_tree(index_of(self), &repo, ours, tree, false)?;
        Self::point(&repo, "HEAD", made, "revert")?;
        Ok(String::new())
    }

    fn cherry_pick(&self, tail: &[&str]) -> R<String> {
        if tail.iter().any(|a| a.starts_with('-')) || tail.is_empty() {
            return self.unsupported();
        }
        let repo = self.open()?;
        let mut picks = Vec::new();
        for spec in tail {
            if spec.contains("..") {
                let mut range = Self::walk(index_of(self), &repo, &[spec])?;
                range.reverse();
                picks.extend(range);
            } else {
                picks.push(Self::commit_of(index_of(self), &repo, spec)?);
            }
        }
        let start = Self::head_id(&repo).ok_or("fatal: HEAD is unborn")?;
        let mut cursor = start;
        for pick in picks {
            cursor = self
                .replay(&repo, pick, cursor)?
                .ok_or_else(|| format!("The previous cherry-pick of {pick} is now empty"))?;
        }
        switch_tree(
            index_of(self),
            &repo,
            Self::tree_of(&repo, start)?,
            Self::tree_of(&repo, cursor)?,
            false,
        )?;
        Self::point(&repo, "HEAD", cursor, "cherry-pick")?;
        Ok(String::new())
    }

    fn rebase(&self, tail: &[&str]) -> R<String> {
        let upstream = match tail {
            ["-q" | "--quiet", upstream] | [upstream] if !upstream.starts_with('-') => *upstream,
            _ => return self.unsupported(),
        };
        let repo = self.open()?;
        let branch = Self::head_branch(&repo).ok_or_else(|| no_form(self.all))?;
        let head = Self::head_id(&repo).ok_or("fatal: HEAD is unborn")?;
        let onto = Self::commit_of(index_of(self), &repo, upstream)?;
        if Self::is_ancestor(&repo, onto, head) {
            return Ok(String::new());
        }
        let range = Self::upstream_range(&repo, head, onto)?;
        let mut cursor = onto;
        for commit in range {
            if repo.find_commit(commit).map_err(s)?.parent_ids().count() > 1 {
                continue;
            }
            if let Some(next) = self.replay(&repo, commit, cursor)? {
                cursor = next;
            }
        }
        switch_tree(
            index_of(self),
            &repo,
            Self::tree_of(&repo, head)?,
            Self::tree_of(&repo, cursor)?,
            false,
        )?;
        Self::point(
            &repo,
            &branch,
            cursor,
            &format!("rebase (finish): {branch} onto {onto}"),
        )?;
        Ok(String::new())
    }

    // ------------------------------------------------------------ remotes

    /// The repository a remote name or URL names, its URL, and its name when it
    /// is a configured remote.
    fn remote_repo(
        &self,
        repo: Option<&Repository>,
        spec: &str,
    ) -> R<(Repository, String, Option<String>)> {
        let configured =
            repo.and_then(|r| config_read(&Self::config_file(r), &format!("remote.{spec}.url")));
        let (url, name) = match configured {
            Some(url) => (url, Some(spec.to_owned())),
            None => (spec.to_owned(), None),
        };
        let path = if let Some(path) = url.strip_prefix("file://") {
            PathBuf::from(path)
        } else if url.contains("://") || url.contains('@') {
            return Err(format!(
                "git_in: the network remote `{url}` has no in-process form: `git {}`",
                self.all.join(" ")
            ));
        } else {
            let base = repo
                .and_then(Repository::workdir)
                .map_or_else(|| self.dir.clone(), Path::to_path_buf);
            base.join(&url)
        };
        let remote = self.open_at(&path)?;
        Ok((remote, url, name))
    }

    fn push(&self, tail: &[&str]) -> R<String> {
        let mut upstream = false;
        let mut positional = Vec::new();
        for arg in tail {
            match *arg {
                "-q" | "--quiet" => {}
                "-u" | "--set-upstream" => upstream = true,
                other if other.starts_with('-') => return self.unsupported(),
                other => positional.push(other),
            }
        }
        let [remote, specs @ ..] = positional.as_slice() else {
            return self.unsupported();
        };
        if specs.is_empty() {
            return self.unsupported();
        }
        let repo = self.open()?;
        let (theirs, _, name) = self.remote_repo(Some(&repo), remote)?;
        for spec in specs {
            let (src, dst) = spec.split_once(':').unwrap_or((spec, spec));
            let id = Self::resolve(index_of(self), &repo, src)?;
            let dst = if dst.starts_with("refs/") {
                dst.to_owned()
            } else if src == "HEAD" {
                Self::head_branch(&repo).ok_or_else(|| no_form(self.all))?
            } else {
                format!("refs/heads/{dst}")
            };
            if let Some(old) = Self::ref_id(&theirs, &dst)
                && !Self::is_ancestor(&repo, old, id)
            {
                return Err(format!("! [rejected] {dst} (non-fast-forward)"));
            }
            if theirs.workdir().is_some()
                && Self::head_branch(&theirs).as_deref() == Some(dst.as_str())
                && !matches!(
                    config_read(&Self::config_file(&theirs), "receive.denyCurrentBranch")
                        .as_deref(),
                    Some("ignore" | "warn" | "false")
                )
            {
                return Err(format!(
                    "! [remote rejected] {dst} (branch is currently checked out)"
                ));
            }
            copy_objects(&repo, &theirs, &[id], None)?;
            Self::point(&theirs, &dst, id, "push")?;
            if let (Some(name), Some(branch)) = (&name, dst.strip_prefix("refs/heads/")) {
                Self::point(
                    &repo,
                    &format!("refs/remotes/{name}/{branch}"),
                    id,
                    "update by push",
                )?;
                if upstream {
                    let file = Self::config_file(&repo);
                    config_edit(&file, &format!("branch.{branch}.remote"), Some(name))?;
                    config_edit(&file, &format!("branch.{branch}.merge"), Some(&dst))?;
                }
            }
        }
        Ok(String::new())
    }

    fn fetch(&self, tail: &[&str]) -> R<String> {
        let mut depth = None;
        let mut positional = Vec::new();
        let mut i = 0;
        while i < tail.len() {
            match tail[i] {
                "-q" | "--quiet" => {}
                "--depth" => {
                    i += 1;
                    depth = Some(
                        tail.get(i)
                            .and_then(|d| d.parse().ok())
                            .ok_or_else(|| no_form(self.all))?,
                    );
                }
                other if other.starts_with('-') => return self.unsupported(),
                other => positional.push(other),
            }
            i += 1;
        }
        let [remote, specs @ ..] = positional.as_slice() else {
            return self.unsupported();
        };
        if specs.is_empty() {
            return self.unsupported();
        }
        let repo = self.open()?;
        let (theirs, url, name) = self.remote_repo(Some(&repo), remote)?;
        let mut fetch_head = String::new();
        for spec in specs {
            let (src, dst) = match spec.split_once(':') {
                Some((src, dst)) => (src, Some(dst)),
                None => (*spec, None),
            };
            let full = if src.starts_with("refs/") {
                src.to_owned()
            } else {
                format!("refs/heads/{src}")
            };
            let id = Self::ref_id(&theirs, &full)
                .ok_or_else(|| format!("fatal: couldn't find remote ref {src}"))?;
            let boundary = copy_objects(&theirs, &repo, &[id], depth)?;
            add_shallow(&repo, &boundary)?;
            let branch = Self::short_name(&full);
            let _ = writeln!(fetch_head, "{id}\t\tbranch '{branch}' of {url}");
            if let Some(dst) = dst {
                Self::point(&repo, dst, id, "fetch")?;
            } else if let Some(name) = &name
                && let Some(tracking) = mapped_by_refspec(&repo, name, &full)
            {
                // ONLY WHERE THE REMOTE'S REFSPEC MAPS IT, as git's opportunistic
                // update: a single-branch clone's `fetch origin main` writes
                // FETCH_HEAD and no `origin/main`.
                Self::point(&repo, &tracking, id, "fetch")?;
            }
        }
        std::fs::write(repo.git_dir().join("FETCH_HEAD"), fetch_head).map_err(s)?;
        Ok(String::new())
    }

    fn clone(&self, tail: &[&str]) -> R<String> {
        let (mut depth, mut branch, mut single, mut no_local) = (None, None, false, false);
        let mut blobless = false;
        let mut positional = Vec::new();
        let mut i = 0;
        while i < tail.len() {
            match tail[i] {
                "-q" | "--quiet" => {}
                "--depth" => {
                    i += 1;
                    depth = Some(
                        tail.get(i)
                            .and_then(|d| d.parse::<usize>().ok())
                            .ok_or_else(|| no_form(self.all))?,
                    );
                }
                "-b" | "--branch" => {
                    i += 1;
                    branch = Some(*tail.get(i).ok_or_else(|| no_form(self.all))?);
                }
                "--single-branch" => single = true,
                "--no-local" => no_local = true,
                "--filter=blob:none" => blobless = true,
                other if other.starts_with('-') => return self.unsupported(),
                other => positional.push(other),
            }
            i += 1;
        }
        let [source, dest] = positional.as_slice() else {
            return self.unsupported();
        };
        let (theirs, url, _) = self.remote_repo(None, source)?;
        // A local path clone ignores `--depth`, as git does; `file://` and
        // `--no-local` honour it.
        let depth = depth.filter(|_| url.starts_with("file://") || no_local);
        let single = single || depth.is_some();
        let dest = self.path(dest);
        std::fs::create_dir_all(&dest).map_err(s)?;
        gix::init(&dest).map_err(s)?;
        let repo = self.open_at(&dest)?;
        let stored = if url.starts_with("file://") {
            url.clone()
        } else {
            std::fs::canonicalize(self.dir.join(&url))
                .map_err(s)?
                .display()
                .to_string()
        };
        let file = Self::config_file(&repo);
        config_edit(&file, "remote.origin.url", Some(&stored))?;
        let remote_head = Self::head_branch(&theirs);
        let chosen = match branch {
            Some(b) => format!("refs/heads/{b}"),
            None => remote_head
                .clone()
                .ok_or("clone: the remote HEAD is detached")?,
        };
        let short = Self::short_name(&chosen).to_owned();
        config_edit(
            &file,
            "remote.origin.fetch",
            Some(&if single {
                format!("+{chosen}:refs/remotes/origin/{short}")
            } else {
                "+refs/heads/*:refs/remotes/origin/*".to_owned()
            }),
        )?;
        let refs = Self::all_refs(&theirs)?;
        let heads: Vec<(String, ObjectId)> = refs
            .iter()
            .filter(|(n, _)| {
                if single {
                    **n == chosen
                } else {
                    n.starts_with("refs/heads/")
                }
            })
            .map(|(n, id)| (n.clone(), *id))
            .collect();
        let tip = refs
            .get(&chosen)
            .copied()
            .ok_or_else(|| format!("fatal: Remote branch {short} not found in upstream origin"))?;
        let ids: Vec<ObjectId> = heads.iter().map(|(_, id)| *id).collect();
        let boundary = copy_objects_filtered(&theirs, &repo, &ids, depth, blobless)?;
        add_shallow(&repo, &boundary)?;
        if blobless {
            // THE CHECKOUT'S BLOBS, AS GIT FETCHES THEM ON DEMAND: a blobless
            // clone checks its tip out, which brings that tree's files and no
            // other blob; and the remote is a promisor, as git records it.
            let tree = theirs
                .find_commit(tip)
                .map_err(s)?
                .tree_id()
                .map_err(s)?
                .detach();
            copy_tree_blobs(&theirs, &repo, tree)?;
            config_edit(&file, "remote.origin.promisor", Some("true"))?;
            config_edit(&file, "remote.origin.partialclonefilter", Some("blob:none"))?;
        }
        for (name, id) in &heads {
            Self::point(
                &repo,
                &format!("refs/remotes/origin/{}", Self::short_name(name)),
                *id,
                "clone",
            )?;
        }
        if depth.is_none() {
            for (name, id) in refs.iter().filter(|(n, _)| n.starts_with("refs/tags/")) {
                if copy_objects(&theirs, &repo, &[*id], None).is_ok() {
                    Self::point(&repo, name, *id, "clone")?;
                }
            }
        } else {
            // TAG FOLLOWING ON A SHALLOW CLONE, as git does it: a tag comes
            // along when the commit it names was fetched, and only its own
            // object, never the history behind it.
            for (name, id) in refs.iter().filter(|(n, _)| n.starts_with("refs/tags/")) {
                let object = theirs.find_object(*id).map_err(s)?;
                let peeled = object.clone().peel_to_commit().map_err(s)?.id;
                if !repo.has_object(peeled) {
                    continue;
                }
                if object.kind == gix::objs::Kind::Tag {
                    repo.write_buf(object.kind, &object.data).map_err(s)?;
                }
                Self::point(&repo, name, *id, "clone")?;
            }
        }
        // `origin/HEAD` IS WRITTEN FOR A SINGLE-BRANCH CLONE TOO when that
        // branch is the remote's HEAD, as git does: `--depth` implies
        // single-branch, and a depth clone with no `origin/HEAD` gave the land
        // target as none (E11: every base fact read `None`).
        if let Some(head) = remote_head
            .as_ref()
            .filter(|head| !single || **head == chosen)
        {
            Self::set_ref(
                &repo,
                "refs/remotes/origin/HEAD",
                gix::refs::Target::Symbolic(
                    format!("refs/remotes/origin/{}", Self::short_name(head))
                        .as_str()
                        .try_into()
                        .map_err(s)?,
                ),
                false,
                "clone",
            )?;
        }
        Self::point(&repo, &chosen, tip, "clone")?;
        Self::attach(&repo, &chosen, "clone")?;
        config_edit(&file, &format!("branch.{short}.remote"), Some("origin"))?;
        config_edit(&file, &format!("branch.{short}.merge"), Some(&chosen))?;
        switch_tree(
            index_of(self),
            &repo,
            ObjectId::empty_tree(repo.object_hash()),
            Self::tree_of(&repo, tip)?,
            true,
        )?;
        Ok(String::new())
    }

    // ----------------------------------------------------------- worktrees

    fn worktree(&self, tail: &[&str]) -> R<String> {
        let repo = self.open()?;
        let common = repo.common_dir().to_path_buf();
        match tail.split_first() {
            Some((&"add", rest)) => self.worktree_add(&repo, &common, rest),
            Some((&"lock", [target])) => {
                let id = worktree_id(&common, &self.path(target))?;
                std::fs::write(common.join("worktrees").join(id).join("locked"), "").map_err(s)?;
                Ok(String::new())
            }
            Some((&"remove", ["--force" | "-f", target] | [target, "--force" | "-f"])) => {
                let top = self.path(target);
                let id = worktree_id(&common, &top)?;
                std::fs::remove_dir_all(&top).map_err(s)?;
                std::fs::remove_dir_all(common.join("worktrees").join(id)).map_err(s)?;
                Ok(String::new())
            }
            // `git worktree prune -v` reports on STDERR; its stdout is empty.
            Some((&"prune", ["--dry-run" | "-n", "-v"])) => Ok(String::new()),
            Some((&"list", ["--porcelain"])) => {
                let mut out = String::new();
                if let Some(top) = repo.workdir().filter(|_| repo.git_dir() == common) {
                    out.push_str(&describe_worktree(&repo, top, &common.join("HEAD"))?);
                } else if repo.git_dir() == common {
                    let _ = write!(out, "worktree {}\nbare\n\n", common.display());
                } else if let Some(main) = common.parent() {
                    out.push_str(&describe_worktree(&repo, main, &common.join("HEAD"))?);
                }
                let mut ids: Vec<_> = std::fs::read_dir(common.join("worktrees"))
                    .map_or_default(|d| d.flatten().map(|e| e.path()).collect());
                ids.sort();
                for admin in ids {
                    let gitdir =
                        batten::fsio::stream::source_text(admin.join("gitdir")).unwrap_or_default();
                    let top = Path::new(gitdir.trim())
                        .parent()
                        .map_or_default(Path::to_path_buf);
                    let mut block = describe_worktree(&repo, &top, &admin.join("HEAD"))?;
                    block.pop();
                    if let Ok(reason) = batten::fsio::stream::source_text(admin.join("locked")) {
                        if reason.trim().is_empty() {
                            block.push_str("locked\n");
                        } else {
                            let _ = writeln!(block, "locked {}", reason.trim());
                        }
                    }
                    if !top.exists() {
                        block.push_str("prunable gitdir file points to non-existent location\n");
                    }
                    block.push('\n');
                    out.push_str(&block);
                }
                Ok(out)
            }
            _ => self.unsupported(),
        }
    }

    fn worktree_add(&self, repo: &Repository, common: &Path, rest: &[&str]) -> R<String> {
        let mut detach = false;
        let mut new_branch = None;
        let mut positional = Vec::new();
        let mut i = 0;
        while i < rest.len() {
            match rest[i] {
                "-q" | "--quiet" => {}
                "--detach" => detach = true,
                "-b" => {
                    i += 1;
                    new_branch = Some(*rest.get(i).ok_or_else(|| no_form(self.all))?);
                }
                other if other.starts_with('-') => return self.unsupported(),
                other => positional.push(other),
            }
            i += 1;
        }
        let (path, commitish) = match positional.as_slice() {
            [path] => (*path, None),
            [path, commitish] => (*path, Some(*commitish)),
            _ => return self.unsupported(),
        };
        let target = self.path(path);
        let base = target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .ok_or_else(|| no_form(self.all))?;
        let mut id = base.clone();
        let mut n = 1;
        while common.join("worktrees").join(&id).exists() {
            id = format!("{base}{n}");
            n += 1;
        }
        let existing = commitish.filter(|c| {
            !detach
                && new_branch.is_none()
                && Self::ref_id(repo, &format!("refs/heads/{c}")).is_some()
        });
        let branch = if detach {
            None
        } else if let Some(b) = new_branch {
            Some(b.to_owned())
        } else if let Some(b) = existing {
            Some(b.to_owned())
        } else if commitish.is_none() {
            Some(base.clone())
        } else {
            None
        };
        // AN UNBORN HEAD ADDS AN ORPHAN, as git 2.42 does: no commit to check
        // out, so the worktree is its admin files and an unborn branch named
        // for its directory.
        if commitish.is_none() && !detach && Self::head_id(repo).is_none() {
            let full = format!("refs/heads/{}", branch.as_deref().unwrap_or(&base));
            let admin = common.join("worktrees").join(&id);
            std::fs::create_dir_all(&admin).map_err(s)?;
            std::fs::create_dir_all(&target).map_err(s)?;
            let dotgit = target.join(".git");
            std::fs::write(&dotgit, format!("gitdir: {}\n", admin.display())).map_err(s)?;
            std::fs::write(admin.join("HEAD"), format!("ref: {full}\n")).map_err(s)?;
            std::fs::write(admin.join("commondir"), "../..\n").map_err(s)?;
            std::fs::write(admin.join("gitdir"), format!("{}\n", dotgit.display())).map_err(s)?;
            return Ok(String::new());
        }
        let commit = match commitish {
            Some(c) => Self::commit_of(index_of(self), repo, c)?,
            None => Self::head_id(repo).ok_or("fatal: invalid reference: HEAD")?,
        };
        if let Some(b) = &branch
            && existing.is_none()
            && Self::ref_id(repo, &format!("refs/heads/{b}")).is_some()
        {
            return Err(format!("fatal: a branch named '{b}' already exists"));
        }
        batten::gitwrite::link_detached(
            &batten_ambient::host::HostEnv::default(),
            common,
            &target,
            &commit.to_string(),
            &id,
        )
        .map_err(s)?;
        if let Some(b) = branch {
            let full = format!("refs/heads/{b}");
            if existing.is_none() {
                Self::point(repo, &full, commit, "branch: Created from HEAD")?;
            }
            std::fs::write(
                common.join("worktrees").join(&id).join("HEAD"),
                format!("ref: {full}\n"),
            )
            .map_err(s)?;
        }
        Ok(String::new())
    }
}

// ===================================================================== helpers

fn render(repo: &Repository, id: ObjectId, format: &str) -> R<String> {
    let commit = repo.find_commit(id).map_err(s)?;
    let raw = commit.message_raw().map_err(s)?.to_str_lossy().into_owned();
    let subject = raw
        .split("\n\n")
        .next()
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .collect::<Vec<_>>()
        .join(" ");
    Ok(format
        .replace("%H", &id.to_string())
        .replace("%s", &subject)
        .replace("%B", &raw))
}

/// git's `--cleanup=whitespace` over a `-m` message, newline-terminated.
fn cleanup(message: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut blank = false;
    for line in message.lines().map(str::trim_end) {
        if line.is_empty() {
            blank = !out.is_empty();
            continue;
        }
        if blank {
            out.push("");
            blank = false;
        }
        out.push(line);
    }
    let mut text = out.join("\n");
    text.push('\n');
    text
}

fn glob(pattern: &str, literal_separator: bool) -> R<globset::GlobMatcher> {
    Ok(globset::GlobBuilder::new(pattern)
        .literal_separator(literal_separator)
        .build()
        .map_err(s)?
        .compile_matcher())
}

/// A pathspec covers `path`: the whole tree, the path itself, or a directory
/// holding it.
fn covers(spec: &str, path: &[u8]) -> bool {
    spec.is_empty()
        || path == spec.as_bytes()
        || (path.starts_with(spec.as_bytes()) && path.get(spec.len()) == Some(&b'/'))
}

/// [`covers`], or a glob over the whole path (`*` crossing `/`, as git's
/// pathspec does).
fn matches_spec(spec: &str, path: &[u8]) -> bool {
    covers(spec.trim_end_matches('/'), path)
        || (spec.contains(['*', '?', '['])
            && glob(spec, false).is_ok_and(|g| g.is_match(path.to_str_lossy().as_ref())))
}

/// `path` as git prints it: C-quoted when it holds a byte git escapes.
fn quoted(path: &[u8], quote_high: bool) -> String {
    let needs = path
        .iter()
        .any(|&b| b < 0x20 || b == b'"' || b == b'\\' || b == 0x7f || (quote_high && b >= 0x80));
    if !needs {
        return path.to_str_lossy().into_owned();
    }
    let mut out = String::from("\"");
    for &b in path {
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\t' => out.push_str("\\t"),
            b'\n' => out.push_str("\\n"),
            b if b < 0x20 || b == 0x7f || (quote_high && b >= 0x80) => {
                let _ = write!(out, "\\{b:03o}");
            }
            b => out.push(char::from(b)),
        }
    }
    if !quote_high {
        // Re-decode any multi-byte UTF-8 that was pushed byte by byte.
        let bytes: Vec<u8> = out
            .chars()
            .map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?'))
            .collect();
        out = String::from_utf8_lossy(&bytes).into_owned();
    }
    out.push('"');
    out
}

fn octal(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::BlobExecutable => "100755",
        EntryKind::Link => "120000",
        EntryKind::Commit => "160000",
        EntryKind::Tree => "040000",
        EntryKind::Blob => "100644",
    }
}

fn mode_of(kind: EntryKind) -> Mode {
    match kind {
        EntryKind::BlobExecutable => Mode::FILE_EXECUTABLE,
        EntryKind::Link => Mode::SYMLINK,
        EntryKind::Commit => Mode::COMMIT,
        EntryKind::Tree => Mode::DIR,
        EntryKind::Blob => Mode::FILE,
    }
}

fn kind_of(mode: Mode) -> EntryKind {
    if mode == Mode::FILE_EXECUTABLE {
        EntryKind::BlobExecutable
    } else if mode == Mode::SYMLINK {
        EntryKind::Link
    } else if mode == Mode::COMMIT {
        EntryKind::Commit
    } else {
        EntryKind::Blob
    }
}

fn mode_from_octal(text: &str) -> Option<Mode> {
    Some(match text {
        "100644" | "644" => Mode::FILE,
        "100755" | "755" => Mode::FILE_EXECUTABLE,
        "120000" => Mode::SYMLINK,
        "160000" => Mode::COMMIT,
        _ => return None,
    })
}

fn flatten(repo: &Repository, tree: ObjectId) -> R<Flat> {
    fn into(repo: &Repository, tree: ObjectId, prefix: &[u8], out: &mut Flat) -> R<()> {
        if tree == ObjectId::empty_tree(repo.object_hash()) {
            return Ok(());
        }
        let found = repo.find_tree(tree).map_err(s)?;
        let decoded = found.decode().map_err(s)?;
        for entry in &decoded.entries {
            let mut path = prefix.to_vec();
            path.extend_from_slice(entry.filename);
            if entry.mode.is_tree() {
                path.push(b'/');
                into(repo, entry.oid.to_owned(), &path, out)?;
            } else {
                out.insert(
                    BString::from(path),
                    (entry.mode.kind(), entry.oid.to_owned()),
                );
            }
        }
        Ok(())
    }
    let mut out = Flat::new();
    into(repo, tree, b"", &mut out)?;
    Ok(out)
}

/// The paths whose entry differs between `before` and `after`, with an exact
/// rename's old path folded into its new one (git's `diff.renames`).
fn names_changed(before: &Flat, after: &Flat) -> Vec<BString> {
    let rows = changes(before, after);
    let added: BTreeSet<ObjectId> = rows
        .iter()
        .filter(|(_, x)| *x == 'A')
        .filter_map(|(p, _)| after.get(p).map(|e| e.1))
        .collect();
    rows.into_iter()
        .filter(|(p, x)| !(*x == 'D' && before.get(p).is_some_and(|e| added.contains(&e.1))))
        .map(|(p, _)| p)
        .collect()
}

/// `A`/`M`/`D` per changed path, `before` to `after`.
fn changes(before: &Flat, after: &Flat) -> Vec<(BString, char)> {
    let paths: BTreeSet<&BString> = before.keys().chain(after.keys()).collect();
    paths
        .into_iter()
        .filter_map(|p| match (before.get(p), after.get(p)) {
            (None, Some(_)) => Some((p.clone(), 'A')),
            (Some(_), None) => Some((p.clone(), 'D')),
            (Some(a), Some(b)) if a != b => Some((p.clone(), 'M')),
            _ => None,
        })
        .collect()
}

/// The index file this call reads and writes: `GIT_INDEX_FILE`'s, carried on
/// the call from [`run_with`] (AU5; it was a `thread_local!`, banned), or the
/// repository's own.
fn index_path(index_file: Option<&Path>, repo: &Repository) -> PathBuf {
    index_file.map_or_else(|| repo.index_path(), Path::to_path_buf)
}

fn staged(index_file: Option<&Path>, repo: &Repository) -> R<Staged> {
    let mut out = Staged::new();
    let path = index_path(index_file, repo);
    if !path.exists() {
        return Ok(out);
    }
    let index = gix::index::File::at(
        &path,
        repo.object_hash(),
        false,
        gix::index::decode::Options::default(),
    )
    .map_err(s)?;
    for entry in index.entries() {
        let id = if entry
            .flags
            .contains(gix::index::entry::Flags::INTENT_TO_ADD)
        {
            INTENT
        } else {
            entry.id
        };
        out.insert(entry.path(&index).to_owned(), (entry.mode, id, entry.stat));
    }
    Ok(out)
}

fn write_staged(index_file: Option<&Path>, repo: &Repository, map: &Staged) -> R<()> {
    let mut state = gix::index::State::new(repo.object_hash());
    for (path, (mode, id, stat)) in map {
        let (id, flags) = if *id == INTENT {
            (
                ObjectId::empty_blob(repo.object_hash()),
                gix::index::entry::Flags::INTENT_TO_ADD | gix::index::entry::Flags::EXTENDED,
            )
        } else {
            (*id, gix::index::entry::Flags::empty())
        };
        state.dangerously_push_entry(*stat, id, flags, *mode, path.as_ref());
    }
    state.sort_entries();
    let mut file = gix::index::File::from_state(state, index_path(index_file, repo));
    file.write(
        gix::index::write::Options::default(),
        gix_fs::SharedPermissions::Umask,
    )
    .map_err(s)
}

/// The tree the index describes, written to the odb.
fn index_tree(repo: &Repository, index: &Staged) -> R<ObjectId> {
    #[derive(Default)]
    struct Dir {
        files: Vec<(BString, EntryKind, ObjectId)>,
        dirs: BTreeMap<BString, Dir>,
    }
    fn write(repo: &Repository, dir: Dir) -> R<ObjectId> {
        let mut entries = Vec::new();
        for (name, kind, oid) in dir.files {
            entries.push(gix::objs::tree::Entry {
                mode: kind.into(),
                filename: name,
                oid,
            });
        }
        for (name, sub) in dir.dirs {
            let oid = write(repo, sub)?;
            entries.push(gix::objs::tree::Entry {
                mode: EntryKind::Tree.into(),
                filename: name,
                oid,
            });
        }
        entries.sort();
        Ok(repo
            .write_object(&gix::objs::Tree { entries })
            .map_err(s)?
            .detach())
    }
    let mut root = Dir::default();
    for (path, (mode, id, _)) in index.iter().filter(|(_, (_, id, _))| *id != INTENT) {
        let mut parts: Vec<&[u8]> = path.split(|b| *b == b'/').collect();
        let name = parts.pop().unwrap_or_default();
        let mut at = &mut root;
        for part in parts {
            at = at.dirs.entry(BString::from(part)).or_default();
        }
        at.files.push((BString::from(name), kind_of(*mode), *id));
    }
    write(repo, root)
}

fn stat_of(path: &Path) -> Stat {
    gix::index::fs::Metadata::from_path_no_follow(path)
        .ok()
        .and_then(|meta| Stat::from_fs(&meta).ok())
        .unwrap_or_default()
}

/// The file at `full` as the index would record it, or `None` when absent.
fn on_disk(full: &Path, prior: Mode, filemode: bool) -> Option<(Mode, Vec<u8>)> {
    let meta = full.symlink_metadata().ok()?;
    if meta.file_type().is_symlink() {
        let target = std::fs::read_link(full).ok()?;
        return Some((
            Mode::SYMLINK,
            target.to_string_lossy().into_owned().into_bytes(),
        ));
    }
    if meta.is_dir() {
        return (prior == Mode::COMMIT).then(|| (Mode::COMMIT, Vec::new()));
    }
    // A PIPE, A SOCKET OR A DEVICE IS NOTHING TO GIT, and reading a pipe no
    // writer closes never ends.
    if !meta.is_file() {
        return None;
    }
    let body = batten::fsio::stream::source_bytes(full).ok()?;
    let mode = if !filemode && (prior == Mode::FILE || prior == Mode::FILE_EXECUTABLE) {
        prior
    } else if executable(&meta) {
        Mode::FILE_EXECUTABLE
    } else {
        Mode::FILE
    };
    Some((mode, body))
}

#[cfg(unix)]
fn executable(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn executable(_meta: &std::fs::Metadata) -> bool {
    false
}

/// Stage `path` from disk, or drop it from the index when it is gone.
fn update_entry(
    repo: &Repository,
    workdir: &Path,
    index: &mut Staged,
    path: &BString,
    filemode: bool,
) -> R<()> {
    let full = workdir.join(path.to_str_lossy().as_ref());
    let prior = index.get(path).map_or(Mode::FILE, |e| e.0);
    if prior == Mode::COMMIT {
        return Ok(());
    }
    match on_disk(&full, prior, filemode) {
        None => {
            index.remove(path);
        }
        Some((mode, body)) => {
            let id = repo.write_blob(&body).map_err(s)?.detach();
            index.insert(path.clone(), (mode, id, stat_of(&full)));
        }
    }
    Ok(())
}

impl Git<'_> {
    /// `read-tree REV`: the index becomes `REV`'s tree, unstatted.
    fn read_tree(&self, tail: &[&str]) -> R<String> {
        let [rev] = tail else {
            return self.unsupported();
        };
        let repo = self.open()?;
        let commit = Self::commit_of(index_of(self), &repo, rev)?;
        let tree = repo
            .find_commit(commit)
            .map_err(s)?
            .tree_id()
            .map_err(s)?
            .detach();
        let mut index = Staged::new();
        for (path, (kind, id)) in flatten(&repo, tree)? {
            index.insert(path, (mode_of(kind), id, Stat::default()));
        }
        write_staged(index_of(self), &repo, &index)?;
        Ok(String::new())
    }

    /// `check-ignore [-q] PATH`: `Ok` when the excludes ignore `PATH`, the
    /// `Err` a spawned git's exit 1 was when they do not.
    fn check_ignore(&self, tail: &[&str]) -> R<String> {
        let path = match tail {
            ["-q" | "--quiet", path] | [path] => *path,
            _ => return self.unsupported(),
        };
        let repo = self.open()?;
        let state = repo.open_index().ok();
        let empty = gix::index::State::new(repo.object_hash());
        let state_ref: &gix::index::State = state.as_deref().unwrap_or(&empty);
        let mut excludes = repo
            .excludes(
                state_ref,
                None,
                gix::worktree::stack::state::ignore::Source::WorktreeThenIdMappingIfNotSkipped,
            )
            .map_err(s)?;
        let rel = format!("{}{path}", self.prefix(&repo));
        let mode = if repo.workdir().is_some_and(|top| top.join(&rel).is_dir()) {
            Mode::DIR
        } else {
            Mode::FILE
        };
        if excludes.at_path(&rel, Some(mode)).map_err(s)?.is_excluded() {
            Ok(if matches!(tail, ["-q" | "--quiet", _]) {
                String::new()
            } else {
                path.to_owned()
            })
        } else {
            Err(format!("check-ignore: {path} is not ignored"))
        }
    }
}

/// Every file under `workdir` no `.gitignore` excludes, repo-relative.
fn walk(repo: &Repository, workdir: &Path, index: &Staged) -> R<Vec<BString>> {
    walk_with(repo, workdir, index, true)
}

/// [`walk`], with the standard excludes applied only when `exclude` says so:
/// `ls-files --others` without `--exclude-standard` lists ignored files too.
fn walk_with(repo: &Repository, workdir: &Path, index: &Staged, exclude: bool) -> R<Vec<BString>> {
    let state = repo.open_index().ok();
    let empty = gix::index::State::new(repo.object_hash());
    let state_ref: &gix::index::State = state.as_deref().unwrap_or(&empty);
    let mut excludes = repo
        .excludes(
            state_ref,
            None,
            gix::worktree::stack::state::ignore::Source::WorktreeThenIdMappingIfNotSkipped,
        )
        .map_err(s)?;
    let mut out = Vec::new();
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(workdir.join(&rel)) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name == ".git" {
                continue;
            }
            let path = rel.join(&name);
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let key = BString::from(path.to_string_lossy().replace('\\', "/"));
            if kind.is_dir() {
                if entry.path().join(".git").exists() {
                    // A nested repository: tracked only as a gitlink.
                    continue;
                }
                let ignored = exclude
                    && excludes
                        .at_path(&path, Some(Mode::DIR))
                        .map_err(s)?
                        .is_excluded();
                if !ignored
                    || index
                        .keys()
                        .any(|p| p.starts_with(&[key.as_slice(), b"/"].concat()))
                {
                    stack.push(path);
                }
            } else if kind.is_file() || kind.is_symlink() {
                let ignored = exclude
                    && excludes
                        .at_path(&path, Some(Mode::FILE))
                        .map_err(s)?
                        .is_excluded();
                if !ignored {
                    out.push(key);
                }
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Write `id` at `full` with `mode`.
fn materialise(repo: &Repository, full: &Path, mode: Mode, id: ObjectId) -> R<()> {
    if mode == Mode::COMMIT {
        return std::fs::create_dir_all(full).map_err(s);
    }
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent).map_err(s)?;
    }
    if let Ok(meta) = full.symlink_metadata() {
        if meta.is_dir() {
            std::fs::remove_dir_all(full).map_err(s)?;
        } else {
            std::fs::remove_file(full).map_err(s)?;
        }
    }
    let data = repo.find_object(id).map_err(s)?.detach().data;
    if mode == Mode::SYMLINK {
        #[cfg(unix)]
        {
            let target = std::ffi::OsString::from(String::from_utf8_lossy(&data).into_owned());
            return std::os::unix::fs::symlink(target, full).map_err(s);
        }
    }
    std::fs::write(full, &data).map_err(s)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let bits = if mode == Mode::FILE_EXECUTABLE {
            0o755
        } else {
            0o644
        };
        std::fs::set_permissions(full, std::fs::Permissions::from_mode(bits)).map_err(s)?;
    }
    Ok(())
}

/// Remove now-empty directories from `removed`'s parent up to `top`.
fn prune_dirs(top: &Path, removed: &Path) {
    let mut at = removed.parent();
    while let Some(dir) = at {
        if dir == top || std::fs::remove_dir(dir).is_err() {
            break;
        }
        at = dir.parent();
    }
}

/// Move the worktree and index from tree `from` to tree `to`.
///
/// Gentle (`force == false`, a branch switch): only paths whose entry differs
/// between the trees are written or removed, and the index keeps what it holds
/// for every other path, staged changes included. Forced (`reset --hard`, a
/// fresh clone): every path of `to` is written where the disk differs, and
/// every tracked path `to` lacks is removed.
fn switch_tree(
    index_file: Option<&Path>,
    repo: &Repository,
    from: ObjectId,
    to: ObjectId,
    force: bool,
) -> R<()> {
    let a = flatten(repo, from)?;
    let b = flatten(repo, to)?;
    let old = staged(index_file, repo)?;
    let Some(workdir) = repo.workdir().map(Path::to_path_buf) else {
        return Ok(());
    };
    let at = |p: &BString| workdir.join(p.to_str_lossy().as_ref());
    let mut index = Staged::new();
    let gone: BTreeSet<&BString> = if force {
        a.keys()
            .chain(old.keys())
            .filter(|p| !b.contains_key(*p))
            .collect()
    } else {
        a.keys().filter(|p| !b.contains_key(*p)).collect()
    };
    for path in gone {
        let full = at(path);
        if full.symlink_metadata().is_ok() && !full.is_dir() {
            std::fs::remove_file(&full).map_err(s)?;
            prune_dirs(&workdir, &full);
        }
    }
    for (path, (kind, id)) in &b {
        let mode = mode_of(*kind);
        let full = at(path);
        let keep = !force && a.get(path) == Some(&(*kind, *id));
        if keep && let Some(entry) = old.get(path) {
            index.insert(path.clone(), *entry);
            continue;
        }
        let current = on_disk(&full, mode, true).and_then(|(m, body)| {
            gix::objs::compute_hash(repo.object_hash(), gix::objs::Kind::Blob, &body)
                .ok()
                .map(|h| (m, h))
        });
        if (current != Some((mode, *id)) || keep) && (!keep || full.symlink_metadata().is_err()) {
            materialise(repo, &full, mode, *id)?;
        }
        index.insert(path.clone(), (mode, *id, stat_of(&full)));
    }
    if !force {
        for (path, entry) in &old {
            if !a.contains_key(path) && !b.contains_key(path) {
                index.insert(path.clone(), *entry);
            }
        }
    }
    write_staged(index_file, repo, &index)
}

/// Copy every object reachable from `tips` that `to` lacks; answer the shallow
/// boundary when `depth` cuts history.
fn copy_objects(
    from: &Repository,
    to: &Repository,
    tips: &[ObjectId],
    depth: Option<usize>,
) -> R<Vec<ObjectId>> {
    copy_objects_filtered(from, to, tips, depth, false)
}

/// Every blob under `tree`, copied from `from` into `to`: a blobless clone's
/// checkout, which brings its tip's files and no history's.
fn copy_tree_blobs(from: &Repository, to: &Repository, tree: ObjectId) -> R<()> {
    let mut trees = vec![tree];
    while let Some(id) = trees.pop() {
        for entry in &from.find_tree(id).map_err(s)?.decode().map_err(s)?.entries {
            let oid = entry.oid.to_owned();
            if entry.mode.is_tree() {
                trees.push(oid);
            } else if !entry.mode.is_commit() && !to.has_object(oid) {
                let blob = from.find_object(oid).map_err(s)?.detach();
                to.write_buf(blob.kind, &blob.data).map_err(s)?;
            }
        }
    }
    Ok(())
}

/// [`copy_objects`], leaving every blob behind when `blobless`: the object
/// set `--filter=blob:none` transfers, every commit and tree and no file
/// content, so a later read of a history blob finds it missing exactly as in
/// git's own partial clone.
fn copy_objects_filtered(
    from: &Repository,
    to: &Repository,
    tips: &[ObjectId],
    depth: Option<usize>,
    blobless: bool,
) -> R<Vec<ObjectId>> {
    let mut boundary = Vec::new();
    let mut commits: Vec<(ObjectId, usize)> = tips.iter().map(|id| (*id, 1)).collect();
    let mut others: Vec<ObjectId> = Vec::new();
    let mut seen = BTreeSet::new();
    while let Some((id, level)) = commits.pop() {
        if !seen.insert(id) || (depth.is_none() && to.has_object(id)) {
            continue;
        }
        let object = from.find_object(id).map_err(s)?.detach();
        match object.kind {
            gix::objs::Kind::Commit => {
                let commit = from.find_commit(id).map_err(s)?;
                others.push(commit.tree_id().map_err(s)?.detach());
                let parents: Vec<ObjectId> = commit.parent_ids().map(gix::Id::detach).collect();
                if depth.is_some_and(|d| level >= d) {
                    // A commit at the depth is a shallow boundary even when it
                    // is a root: real git lists a depth-1 clone of a one-commit
                    // history in `.git/shallow` and calls it shallow.
                    boundary.push(id);
                } else {
                    commits.extend(parents.into_iter().map(|p| (p, level + 1)));
                }
            }
            gix::objs::Kind::Tag => {
                commits.push((
                    from.find_object(id)
                        .map_err(s)?
                        .into_tag()
                        .target_id()
                        .map_err(s)?
                        .detach(),
                    level,
                ));
            }
            _ => others.push(id),
        }
        to.write_buf(object.kind, &object.data).map_err(s)?;
    }
    while let Some(id) = others.pop() {
        if !seen.insert(id) || to.has_object(id) {
            continue;
        }
        let object = from.find_object(id).map_err(s)?.detach();
        if object.kind == gix::objs::Kind::Tree {
            let tree = from.find_tree(id).map_err(s)?;
            for entry in &tree.decode().map_err(s)?.entries {
                if !entry.mode.is_commit() && (!blobless || entry.mode.is_tree()) {
                    others.push(entry.oid.to_owned());
                }
            }
        }
        to.write_buf(object.kind, &object.data).map_err(s)?;
    }
    Ok(boundary)
}

fn add_shallow(repo: &Repository, boundary: &[ObjectId]) -> R<()> {
    if boundary.is_empty() {
        return Ok(());
    }
    let path = repo.common_dir().join("shallow");
    let mut all: BTreeSet<String> = batten::fsio::stream::source_text(&path)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect();
    all.extend(boundary.iter().map(ToString::to_string));
    let body: String = all.into_iter().fold(String::new(), |mut body, l| {
        let _ = writeln!(body, "{l}");
        body
    });
    std::fs::write(path, body).map_err(s)
}

/// The branch `checkout -` returns to: the `from` of HEAD's last checkout.
/// Where `remote`'s configured `fetch` refspecs put the remote ref `full`, if
/// any does: an exact source, or a `*` glob on both sides.
fn mapped_by_refspec(repo: &Repository, remote: &str, full: &str) -> Option<String> {
    let config = repo.config_snapshot();
    let specs = config.strings(format!("remote.{remote}.fetch").as_str())?;
    specs.iter().find_map(|spec| {
        let spec = spec.to_str_lossy();
        let (src, dst) = spec.trim_start_matches('+').split_once(':')?;
        match (src.split_once('*'), dst.split_once('*')) {
            (Some((pre, post)), Some((dpre, dpost))) => {
                let middle = full.strip_prefix(pre)?.strip_suffix(post)?;
                Some(format!("{dpre}{middle}{dpost}"))
            }
            (None, None) if src == full => Some(dst.to_owned()),
            _ => None,
        }
    })
}

fn previous_branch(repo: &Repository) -> Option<String> {
    let log = batten::fsio::stream::source_text(repo.git_dir().join("logs").join("HEAD")).ok()?;
    log.lines().rev().find_map(|line| {
        let (_, message) = line.split_once('\t')?;
        let rest = message.strip_prefix("checkout: moving from ")?;
        rest.split_once(" to ").map(|(from, _)| from.to_owned())
    })
}

fn worktree_id(common: &Path, target: &Path) -> R<String> {
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let want = canon(target);
    for admin in std::fs::read_dir(common.join("worktrees"))
        .map_err(s)?
        .flatten()
    {
        let gitdir =
            batten::fsio::stream::source_text(admin.path().join("gitdir")).unwrap_or_default();
        if Path::new(gitdir.trim()).parent().map(canon).as_deref() == Some(want.as_path())
            || admin.file_name() == target.as_os_str()
        {
            return Ok(admin.file_name().to_string_lossy().into_owned());
        }
    }
    Err(format!(
        "fatal: '{}' is not a working tree",
        target.display()
    ))
}

fn describe_worktree(repo: &Repository, top: &Path, head_file: &Path) -> R<String> {
    let head = batten::fsio::stream::source_text(head_file).map_err(s)?;
    let head = head.trim();
    let mut out = format!("worktree {}\n", top.display());
    if let Some(name) = head.strip_prefix("ref: ") {
        let id = Git::ref_id(repo, name).unwrap_or_else(|| ObjectId::null(repo.object_hash()));
        let _ = write!(out, "HEAD {id}\nbranch {name}\n");
    } else {
        let _ = write!(out, "HEAD {head}\ndetached\n");
    }
    out.push('\n');
    Ok(out)
}

// ================================================================ config file

/// `section.sub.key` split into its section, subsection and key.
fn split_key(key: &str) -> Option<(String, Option<String>, String)> {
    let (section, rest) = key.split_once('.')?;
    match rest.rsplit_once('.') {
        Some((sub, name)) => Some((
            section.to_ascii_lowercase(),
            Some(sub.to_owned()),
            name.to_ascii_lowercase(),
        )),
        None => Some((
            section.to_ascii_lowercase(),
            None,
            rest.to_ascii_lowercase(),
        )),
    }
}

fn key_eq(a: &str, b: &str) -> bool {
    split_key(a).is_some_and(|ka| split_key(b).is_some_and(|kb| ka == kb))
}

/// A `[section "sub"]` header line, parsed.
fn header(line: &str) -> Option<(String, Option<String>)> {
    let inner = line.trim().strip_prefix('[')?.split_once(']')?.0.trim();
    match inner.split_once(char::is_whitespace) {
        Some((section, sub)) => Some((
            section.to_ascii_lowercase(),
            Some(
                sub.trim()
                    .trim_matches('"')
                    .replace("\\\"", "\"")
                    .replace("\\\\", "\\"),
            ),
        )),
        None => match inner.split_once('.') {
            Some((section, sub)) => Some((section.to_ascii_lowercase(), Some(sub.to_owned()))),
            None => Some((inner.to_ascii_lowercase(), None)),
        },
    }
}

/// A `key = value` line, parsed.
fn entry(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with(['#', ';', '[']) {
        return None;
    }
    let (key, value) = line.split_once('=').unwrap_or((line, "true"));
    let value = value.trim();
    let value = value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(value)
        .replace("\\\"", "\"")
        .replace("\\\\", "\\");
    Some((key.trim().to_ascii_lowercase(), value))
}

fn config_read(file: &Path, key: &str) -> Option<String> {
    let (section, sub, name) = split_key(key)?;
    let text = batten::fsio::stream::source_text(file).ok()?;
    let mut inside = false;
    let mut found = None;
    for line in text.lines() {
        if let Some(h) = header(line) {
            inside = h == (section.clone(), sub.clone());
            continue;
        }
        if inside
            && let Some((k, v)) = entry(line)
            && k == name
        {
            found = Some(v);
        }
    }
    found
}

fn config_subsections(file: &Path, section: &str) -> Vec<String> {
    let text = batten::fsio::stream::source_text(file).unwrap_or_default();
    let mut out: Vec<String> = text
        .lines()
        .filter_map(header)
        .filter(|(sec, _)| sec == section)
        .filter_map(|(_, sub)| sub)
        .collect();
    out.dedup();
    out
}

/// Set (`Some`) or unset (`None`) `key` in `file`; answers whether it was there.
fn config_edit(file: &Path, key: &str, value: Option<&str>) -> R<bool> {
    let (section, sub, name) =
        split_key(key).ok_or_else(|| format!("error: key does not contain a section: {key}"))?;
    let text = batten::fsio::stream::source_text(file).unwrap_or_default();
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let mut inside = false;
    let mut section_end = None;
    let mut hit = None;
    for (i, line) in lines.iter().enumerate() {
        if let Some(h) = header(line) {
            inside = h == (section.clone(), sub.clone());
            if inside {
                section_end = Some(i + 1);
            }
            continue;
        }
        if inside {
            section_end = Some(i + 1);
            if entry(line).is_some_and(|(k, _)| k == name) {
                hit = Some(i);
            }
        }
    }
    let rendered = value.map(|v| {
        let needs = v.starts_with(char::is_whitespace)
            || v.ends_with(char::is_whitespace)
            || v.contains(['#', ';', '"', '\\']);
        let v = if needs {
            format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""))
        } else {
            v.to_owned()
        };
        format!("\t{} = {v}", key.rsplit('.').next().unwrap_or(&name))
    });
    let existed = hit.is_some();
    match (hit, rendered) {
        (Some(i), Some(line)) => lines[i] = line,
        (Some(i), None) => {
            lines.remove(i);
        }
        (None, Some(line)) => {
            if let Some(end) = section_end {
                lines.insert(end, line);
            } else {
                lines.push(match &sub {
                    Some(sub) => format!(
                        "[{section} \"{}\"]",
                        sub.replace('\\', "\\\\").replace('"', "\\\"")
                    ),
                    None => format!("[{section}]"),
                });
                lines.push(line);
            }
        }
        (None, None) => return Ok(false),
    }
    let mut body = lines.join("\n");
    body.push('\n');
    std::fs::write(file, body).map_err(s)?;
    Ok(existed)
}

/// `dir` opened isolated, with NO REFLOG, as git's `fast-import` writes none:
/// the isolated handle has no committer to sign one, and a ref update that
/// tried failed with "Could not update reflog".
fn unlogged(dir: &Path) -> R<Repository> {
    let mut repo = gix::open_opts(dir, gix::open::Options::isolated()).map_err(s)?;
    repo.config_snapshot_mut()
        .set_raw_value("core.logAllRefUpdates", "false")
        .map_err(s)?;
    Ok(repo)
}

/// `git fast-import` over `stream`, in process: the subset the suite's
/// generators write, `commit <ref>`, `committer <name> <<email>> <secs> <tz>`,
/// `data <n>` with its bytes, `from <rev>`, and `M <mode> inline <path>` with
/// its `data`. A commit with no `from` continues its ref's tip, as git's does.
///
/// # Errors
/// A command outside that subset, a short `data`, or a write gix refuses.
pub(crate) fn fast_import(dir: &Path, stream: &[u8]) -> R<()> {
    let repo = unlogged(dir)?;
    let mut tips: std::collections::BTreeMap<String, ObjectId> = std::collections::BTreeMap::new();
    let mut at = 0;
    let line = |at: &mut usize| -> Option<String> {
        let rest = stream.get(*at..)?;
        let end = rest.iter().position(|&byte| byte == b'\n')?;
        *at += end + 1;
        Some(String::from_utf8_lossy(&rest[..end]).into_owned())
    };
    let data = |at: &mut usize, header: &str| -> R<Vec<u8>> {
        let len: usize = header
            .strip_prefix("data ")
            .and_then(|n| n.parse().ok())
            .ok_or_else(|| format!("fast-import: expected `data <n>`, got {header:?}"))?;
        let bytes = stream
            .get(*at..*at + len)
            .ok_or_else(|| String::from("fast-import: short data"))?
            .to_vec();
        *at += len;
        Ok(bytes)
    };
    while let Some(head) = line(&mut at) {
        if head.is_empty() {
            continue;
        }
        let Some(name) = head.strip_prefix("commit ") else {
            return Err(format!("fast-import: no in-process form for {head:?}"));
        };
        let ident = line(&mut at).unwrap_or_default();
        let committer = signature_of(
            ident
                .strip_prefix("committer ")
                .ok_or_else(|| format!("fast-import: expected committer, got {ident:?}"))?,
        )?;
        let header = line(&mut at).unwrap_or_default();
        let message = data(&mut at, &header)?;
        let mut parent = match tips.get(name) {
            Some(tip) => Some(*tip),
            None => repo
                .try_find_reference(name)
                .map_err(s)?
                .and_then(|mut found| found.peel_to_id().ok().map(gix::Id::detach)),
        };
        let mut edits: Vec<(String, gix::ObjectId)> = Vec::new();
        loop {
            let save = at;
            let Some(next) = line(&mut at) else { break };
            // THE OPTIONAL LF AFTER A `data` BLOCK, as git's stream allows: a
            // blank line here is no command, and breaking on it read the next
            // `M` line as a top-level one.
            if next.is_empty() {
                continue;
            }
            if let Some(rev) = next.strip_prefix("from ") {
                // A ref this stream already moved names its in-memory tip.
                if let Some(tip) = tips.get(rev.trim_end_matches("^0")) {
                    parent = Some(*tip);
                    continue;
                }
                parent = Some(
                    repo.rev_parse_single(rev)
                        .map_err(s)?
                        .object()
                        .map_err(s)?
                        .peel_to_commit()
                        .map_err(s)?
                        .id,
                );
            } else if let Some(rest) = next.strip_prefix("M ") {
                let path = rest
                    .splitn(3, ' ')
                    .nth(2)
                    .filter(|_| rest.split(' ').nth(1) == Some("inline"))
                    .ok_or_else(|| format!("fast-import: no in-process form for {next:?}"))?
                    .to_owned();
                let header = line(&mut at).unwrap_or_default();
                let body = data(&mut at, &header)?;
                edits.push((path, repo.write_blob(body).map_err(s)?.detach()));
            } else {
                at = save;
                break;
            }
        }
        let id = imported_commit(&repo, parent, &edits, &committer, message)?;
        tips.insert(name.to_owned(), id);
    }
    // EACH REF WRITTEN ONCE, AT ITS FINAL TIP: a ref update per commit was a
    // lock, a write and a rename per commit, 2,000 of them for the scale
    // fixture's history.
    for (name, id) in tips {
        repo.reference(name, id, PreviousValue::Any, "fast-import")
            .map_err(s)?;
    }
    Ok(())
}

/// One imported commit: `parent`'s tree (or the empty one) with `edits`
/// upserted, written with `committer` as author and committer.
fn imported_commit(
    repo: &Repository,
    parent: Option<ObjectId>,
    edits: &[(String, ObjectId)],
    committer: &gix::actor::Signature,
    message: Vec<u8>,
) -> R<ObjectId> {
    let base = match parent {
        Some(parent) => repo
            .find_commit(parent)
            .map_err(s)?
            .tree_id()
            .map_err(s)?
            .detach(),
        None => ObjectId::empty_tree(repo.object_hash()),
    };
    let mut editor = repo.edit_tree(base).map_err(s)?;
    for (path, blob) in edits {
        editor
            .upsert(path.as_str(), gix::object::tree::EntryKind::Blob, *blob)
            .map_err(s)?;
    }
    let tree = editor.write().map_err(s)?.detach();
    let commit = gix::objs::Commit {
        tree,
        parents: parent.into_iter().collect(),
        author: committer.clone(),
        committer: committer.clone(),
        encoding: None,
        message: message.into(),
        extra_headers: Vec::new(),
    };
    Ok(repo.write_object(&commit).map_err(s)?.detach())
}

/// `name <email> <seconds> <tz>` as a signature.
fn signature_of(ident: &str) -> R<gix::actor::Signature> {
    let (who, when) = ident
        .rsplit_once("> ")
        .ok_or_else(|| format!("fast-import: no email in {ident:?}"))?;
    let (name, email) = who
        .split_once(" <")
        .ok_or_else(|| format!("fast-import: no name in {ident:?}"))?;
    Ok(gix::actor::Signature {
        name: name.into(),
        email: email.into(),
        time: gix::date::parse(when, None).map_err(s)?,
    })
}

/// The identity and dates `git_cli_contract.sh` exports for real git.
const CONTRACT_ENV: &[(&str, &str)] = &[
    ("GIT_AUTHOR_NAME", "t"),
    ("GIT_AUTHOR_EMAIL", "t@example.com"),
    ("GIT_COMMITTER_NAME", "t"),
    ("GIT_COMMITTER_EMAIL", "t@example.com"),
    ("GIT_AUTHOR_DATE", "2000-01-01 00:00:00 +0000"),
    ("GIT_COMMITTER_DATE", "2000-01-01 00:00:00 +0000"),
];

/// Every ref under `repo`, by name, with the object it names.
fn refs_of(repo: &Path) -> BTreeMap<String, String> {
    let repo = gix::open(repo).expect("open the repository");
    let platform = repo.references().expect("list refs");
    platform
        .all()
        .expect("every ref")
        .filter_map(Result::ok)
        .filter_map(|mut reference| {
            let id = reference.peel_to_id().ok()?.to_string();
            Some((reference.name().as_bstr().to_string(), id))
        })
        .collect()
}

// CONTRACT: git_cli
/// The `common::git` fake's contract case: the operations in
/// `git_cli_contract.sh`, run by real git there (built once by gix-testtools)
/// and through [`run_with`] here under the same identity and dates, answer
/// every question the same and leave the same refs on the same commit ids.
#[test]
fn the_git_fake_answers_as_real_git_does() {
    let script =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/git_cli_contract.sh");
    let script = batten::fsio::stream::source_text(script).expect("read the contract script");
    let ops: Vec<Vec<&str>> = script
        .lines()
        .skip_while(|line| *line != "# OPS-BEGIN")
        .skip(1)
        .take_while(|line| *line != "# OPS-END")
        .filter_map(|line| line.strip_prefix("op "))
        // A token the shell needed single-quoted (a format's parentheses) is
        // the same argv with the quotes the shell removes removed here too.
        .map(|line| {
            line.split(' ')
                .map(|token| token.trim_matches('\''))
                .collect()
        })
        .collect();
    assert!(ops.len() > 10, "the contract script lists its operations");

    let real = gix_testtools::scripted_fixture_read_only("git_cli_contract.sh")
        .expect("real git builds the contract fixture");
    let real_answers =
        batten::fsio::stream::source_text(real.join("answers")).expect("real answers");

    let fake = super::scratch("git-cli-contract").join("repo");
    std::fs::create_dir_all(&fake).expect("the fake's repository directory");
    let mut fake_answers = String::new();
    for op in &ops {
        // `at DIR op...` runs the op in DIR, under the repository.
        let (fake, op) = match op.as_slice() {
            ["at", dir, rest @ ..] => (fake.join(dir), rest),
            rest => (fake.clone(), rest),
        };
        match op {
            ["write", path, content] => {
                std::fs::write(fake.join(path), format!("{content}\n")).expect("write");
            }
            #[cfg(unix)]
            ["pipe", path] => super::fifo(&fake.join(path)),
            ["unpipe", path] => {
                std::fs::remove_file(fake.join(path)).expect("remove the pipe");
            }
            ["ask", args @ ..] => {
                let answer = run_with(&fake, args, CONTRACT_ENV).map_or_else(
                    |_| "err".to_owned(),
                    |out| format!("ok {}", out.replace('\n', "|")),
                );
                fake_answers.push_str(&answer);
                fake_answers.push('\n');
            }
            args => {
                run_with(&fake, args, CONTRACT_ENV)
                    .unwrap_or_else(|why| panic!("the fake ran `git {}`: {why}", args.join(" ")));
            }
        }
    }
    assert_eq!(
        fake_answers, real_answers,
        "every question answers as real git's"
    );
    assert_eq!(
        refs_of(&fake),
        refs_of(&real.join("repo")),
        "the same refs on the same ids"
    );
}
