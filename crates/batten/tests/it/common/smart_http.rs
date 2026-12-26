//! An in-process smart-HTTP answerer over a local bare repository: the v0
//! stateless-rpc half of `git http-backend`, written against gix so no case
//! spawns `git upload-pack` or `git receive-pack` (CLOUD-3135).
//!
//! It speaks exactly what batten's own client (`batten_core::lease`) asks for:
//!
//! - the ref advertisement for both services, with the `filter` capability
//!   only where the repository sets `uploadpack.allowFilter`, as git gates it;
//! - upload-pack: `want`/`filter blob:none`/`have`/`done`, no sideband, answered
//!   `ACK <first common>` or `NAK` (git's non-`multi_ack` reply) then a raw
//!   pack of what the wants reach and the common haves do not; a want that is no
//!   advertised tip is `ERR upload-pack: not our ref <id>`, as git refuses it;
//! - receive-pack: a command list (`report-status`, `side-band-64k`) and a
//!   pack, thin or not, whose ref-delta bases may be in the repository; each
//!   command is a compare-and-swap, reported `ok`/`ng` in a band-1 report, with
//!   git's `failed to update ref`, `unpacker error` and `missing necessary
//!   objects` reasons.
use std::fmt::Write as _;

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use batten::lease::{self, Object, ObjectKind, ZERO};

/// The agent this answerer names itself in an advertisement.
const AGENT: &str = "agent=batten-test/smart-http";

/// The largest band payload a `side-band-64k` packet carries.
const BAND_MAX: usize = 65515;

/// One pkt-line.
pub(crate) fn pkt(line: &str) -> Vec<u8> {
    pkt_bytes(line.as_bytes())
}

/// One pkt-line over raw bytes.
fn pkt_bytes(payload: &[u8]) -> Vec<u8> {
    let mut out = format!("{:04x}", payload.len() + 4).into_bytes();
    out.extend_from_slice(payload);
    out
}

/// The body a smart-HTTP exchange at `url` with request `input` answers, from
/// the bare repository at `bare` — what `git http-backend` does.
pub(crate) fn answer(bare: &Path, url: &str, input: &[u8]) -> Vec<u8> {
    if let Some((_, service)) = url.split_once("/info/refs?service=") {
        let mut body = pkt(&format!("# service={service}\n"));
        body.extend_from_slice(b"0000");
        body.extend(advertise(bare, service == "git-receive-pack"));
        body
    } else if url.ends_with("/git-receive-pack") {
        receive_pack(bare, input)
    } else {
        upload_pack(bare, input)
    }
}

/// The repository at `bare`, opened fresh so a write since the last request is
/// seen.
fn open(bare: &Path) -> gix::Repository {
    batten::git::open_fresh(&batten_ambient::host::current().unwrap_or_default(), bare)
        .expect("open the served repository")
}

/// Every ref under `refs/`, by name, with the id it names and, for an annotated
/// tag, the id it peels to.
fn refs(repo: &gix::Repository) -> BTreeMap<String, (gix::ObjectId, Option<gix::ObjectId>)> {
    let mut out = BTreeMap::new();
    let references = repo.references().expect("list the refs");
    for reference in references.all().expect("list the refs").flatten() {
        let name = reference.name().as_bstr().to_string();
        let Some(id) = reference
            .clone()
            .into_fully_peeled_id()
            .ok()
            .map(gix::Id::detach)
        else {
            continue;
        };
        let direct = reference.target().try_id().map(gix::oid::to_owned);
        match direct {
            Some(direct) if direct != id => out.insert(name, (direct, Some(id))),
            _ => out.insert(name, (id, None)),
        };
    }
    out
}

/// A service's advertisement, without the `# service=` banner http-backend adds.
fn advertise(bare: &Path, receive: bool) -> Vec<u8> {
    let repo = open(bare);
    let mut caps = if receive {
        String::from("report-status delete-refs side-band-64k ofs-delta")
    } else {
        let mut caps = String::from("no-progress");
        if allows_filter(&repo) {
            caps.push_str(" filter");
        }
        caps
    };
    let mut lines: Vec<(String, String)> = Vec::new();
    if !receive && let Ok(head) = repo.head_id() {
        lines.push((head.to_string(), String::from("HEAD")));
        if let Ok(Some(target)) = repo.head_name() {
            let _ = write!(caps, " symref=HEAD:{}", target.as_bstr());
        }
    }
    caps.push_str(" object-format=sha1 ");
    caps.push_str(AGENT);
    for (name, (id, peeled)) in refs(&repo) {
        lines.push((id.to_string(), name.clone()));
        if let Some(peeled) = peeled {
            lines.push((peeled.to_string(), format!("{name}^{{}}")));
        }
    }
    if lines.is_empty() {
        lines.push((ZERO.to_owned(), String::from("capabilities^{}")));
    }
    let mut body = Vec::new();
    for (index, (id, name)) in lines.iter().enumerate() {
        if index == 0 {
            body.extend(pkt(&format!("{id} {name}\0{caps}\n")));
        } else {
            body.extend(pkt(&format!("{id} {name}\n")));
        }
    }
    body.extend_from_slice(b"0000");
    body
}

/// Whether the repository's own config sets `uploadpack.allowFilter`.
fn allows_filter(repo: &gix::Repository) -> bool {
    repo.config_snapshot()
        .boolean("uploadpack.allowFilter")
        .unwrap_or(false)
}

/// One pkt-line off `body`: its payload (`None` for a flush) and its length,
/// or `None` where `body` does not start with a whole pkt-line.
fn next_pkt(body: &[u8]) -> Option<(Option<&[u8]>, usize)> {
    let head = std::str::from_utf8(body.get(..4)?).ok()?;
    let len = usize::from_str_radix(head, 16).ok()?;
    match len {
        0 => Some((None, 4)),
        1..=3 => None,
        _ => Some((Some(body.get(4..len)?), len)),
    }
}

/// The pkt-line payloads of `body` up to its first flush, and what follows
/// the flush; `None` where no flush ends the section.
fn section(body: &[u8]) -> Option<(Vec<&[u8]>, &[u8])> {
    let mut lines = Vec::new();
    let mut rest = body;
    loop {
        let (payload, used) = next_pkt(rest)?;
        rest = &rest[used..];
        match payload {
            Some(line) => lines.push(line),
            None => return Some((lines, rest)),
        }
    }
}

/// An object id off the front of `text`.
fn id_of(text: &str) -> Option<gix::ObjectId> {
    gix::ObjectId::from_hex(text.get(..40)?.as_bytes()).ok()
}

/// upload-pack's answer to one stateless request.
fn upload_pack(bare: &Path, input: &[u8]) -> Vec<u8> {
    let repo = open(bare);
    let Some((head, rest)) = section(input) else {
        return Vec::new();
    };
    let mut wants = Vec::new();
    let mut blobs = true;
    for line in head {
        let line = String::from_utf8_lossy(line);
        if let Some(rest) = line.strip_prefix("want ") {
            let Some(id) = id_of(rest) else {
                return Vec::new();
            };
            wants.push(id);
        } else if line.trim_end() == "filter blob:none" {
            blobs = false;
        }
    }
    // ONLY AN ADVERTISED TIP MAY BE WANTED, git's default: a want the refs no
    // longer name is the stateless race the client retries on.
    let tips: HashSet<gix::ObjectId> = refs(&repo)
        .into_values()
        .flat_map(|(id, peeled)| std::iter::once(id).chain(peeled))
        .chain(repo.head_id().ok().map(gix::Id::detach))
        .collect();
    if let Some(stray) = wants.iter().find(|want| !tips.contains(*want)) {
        return pkt(&format!("ERR upload-pack: not our ref {stray}"));
    }
    let mut haves = Vec::new();
    let mut rest = rest;
    while let Some((Some(line), used)) = next_pkt(rest) {
        rest = &rest[used..];
        let line = String::from_utf8_lossy(line);
        if let Some(id) = line.strip_prefix("have ").and_then(id_of)
            && repo.find_object(id).is_ok()
        {
            haves.push(id);
        }
    }
    let mut body = match haves.first() {
        Some(common) => pkt(&format!("ACK {common}\n")),
        None => pkt("NAK\n"),
    };
    let mut excluded = HashSet::new();
    closure(&repo, &haves, &mut excluded, true, &mut Vec::new());
    let mut objects = Vec::new();
    closure(&repo, &wants, &mut excluded, blobs, &mut objects);
    body.extend(lease::pack_of(&objects).expect("write the pack"));
    body
}

/// Every object reachable from `tips` not already in `seen`, pushed onto
/// `out` (blobs only when `blobs`), each added to `seen`.
fn closure(
    repo: &gix::Repository,
    tips: &[gix::ObjectId],
    seen: &mut HashSet<gix::ObjectId>,
    blobs: bool,
    out: &mut Vec<Object>,
) {
    let hash = gix::hash::Kind::Sha1;
    let mut pending = tips.to_vec();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Ok(object) = repo.find_object(id) else {
            continue;
        };
        let (kind, data) = (object.kind, object.data.clone());
        match kind {
            ObjectKind::Commit => {
                let commit = gix::objs::CommitRef::from_bytes(&data, hash).expect("a commit");
                pending.push(commit.tree());
                pending.extend(commit.parents());
            }
            ObjectKind::Tree => {
                let tree = gix::objs::TreeRef::from_bytes(&data, hash).expect("a tree");
                pending.extend(
                    tree.entries
                        .iter()
                        .filter(|entry| !entry.mode.is_commit())
                        .filter(|entry| blobs || entry.mode.is_tree())
                        .map(|entry| entry.oid.to_owned()),
                );
            }
            ObjectKind::Tag => {
                pending.push(
                    gix::objs::TagRef::from_bytes(&data, hash)
                        .expect("a tag")
                        .target(),
                );
            }
            ObjectKind::Blob if !blobs => continue,
            ObjectKind::Blob => {}
        }
        out.push(Object {
            id: id.to_string(),
            kind,
            body: data,
        });
    }
}

/// One receive-pack command.
struct Command {
    old: String,
    new: String,
    name: String,
}

/// The store's declared pre-receive refusal, IN PROCESS (a hook script needs
/// a spawned git, which the suite bans): `hooks/pre-receive-refuses` in the
/// bare repository names a value, and a push whose new tree holds a blob
/// containing it is declined whole, every ref refused, as git declines a push
/// its pre-receive hook exits non-zero on. Its message goes to `said`.
fn refused_by_pre_receive(bare: &Path, commands: &[Command], said: &mut Vec<String>) -> bool {
    let Ok(needle) =
        batten::fsio::stream::source_bytes(bare.join("hooks").join("pre-receive-refuses"))
    else {
        return false;
    };
    let repo = open(bare);
    let holds = |tree: gix::Tree<'_>| -> bool {
        let mut walk = vec![tree];
        while let Some(tree) = walk.pop() {
            let Ok(decoded) = tree.decode() else { continue };
            for entry in &decoded.entries {
                let Ok(object) = repo.find_object(entry.oid) else {
                    continue;
                };
                if entry.mode.is_tree() {
                    walk.push(object.into_tree());
                } else if object
                    .data
                    .windows(needle.len())
                    .any(|window| window == needle.as_slice())
                {
                    return true;
                }
            }
        }
        false
    };
    let refuses = commands.iter().any(|command| {
        id_of(&command.new)
            .and_then(|id| repo.find_commit(id).ok())
            .and_then(|commit| commit.tree().ok())
            .is_some_and(holds)
    });
    if refuses {
        said.push(String::from("rejected: a row this store refuses\n"));
    }
    refuses
}

/// receive-pack's answer to one stateless request.
fn receive_pack(bare: &Path, input: &[u8]) -> Vec<u8> {
    let Some((lines, pack)) = section(input) else {
        return Vec::new();
    };
    let mut commands = Vec::new();
    let mut banded = false;
    for (index, line) in lines.iter().enumerate() {
        let line = String::from_utf8_lossy(line);
        let (command, caps) = line.split_once('\0').unwrap_or((&line, ""));
        if index == 0 {
            banded = caps.split_whitespace().any(|cap| cap == "side-band-64k");
        }
        let mut parts = command.trim_end_matches('\n').splitn(3, ' ');
        let (Some(old), Some(new), Some(name)) = (parts.next(), parts.next(), parts.next()) else {
            return Vec::new();
        };
        commands.push(Command {
            old: old.to_owned(),
            new: new.to_owned(),
            name: name.to_owned(),
        });
    }
    let deletes_only = commands.iter().all(|command| command.new == ZERO);
    let unpacked = if deletes_only {
        true
    } else {
        objects_of(bare, pack)
            .and_then(|objects| {
                batten::gitwrite::write_objects(
                    &batten_ambient::host::current().unwrap_or_default(),
                    bare,
                    &objects,
                )
                .ok()
            })
            .is_some()
    };
    let mut said = Vec::new();
    let mut report = if unpacked {
        pkt("unpack ok\n")
    } else {
        pkt("unpack index-pack abnormal exit\n")
    };
    let declined = unpacked && refused_by_pre_receive(bare, &commands, &mut said);
    for command in &commands {
        let verdict = if declined {
            Err(String::from("pre-receive hook declined"))
        } else if unpacked {
            update(bare, command, &mut said)
        } else {
            Err(String::from("unpacker error"))
        };
        report.extend(match verdict {
            Ok(()) => pkt(&format!("ok {}\n", command.name)),
            Err(reason) => pkt(&format!("ng {} {reason}\n", command.name)),
        });
    }
    report.extend_from_slice(b"0000");
    if !banded {
        return report;
    }
    let mut body = Vec::new();
    for message in said {
        let mut payload = vec![2];
        payload.extend_from_slice(message.as_bytes());
        body.extend(pkt_bytes(&payload));
    }
    for chunk in report.chunks(BAND_MAX) {
        let mut payload = vec![1];
        payload.extend_from_slice(chunk);
        body.extend(pkt_bytes(&payload));
    }
    body.extend_from_slice(b"0000");
    body
}

/// Apply one command as a compare-and-swap, or the reason it was refused; a
/// lock failure's message goes to `said`, as git's `rp_error` sends it.
fn update(bare: &Path, command: &Command, said: &mut Vec<String>) -> Result<(), String> {
    let repo = open(bare);
    // THE CURRENT BRANCH IS NEVER DELETED (git's `receive.denyDeleteCurrent`,
    // refuse by default, bare or not; found by this fake's contract case):
    // checked before the compare-and-swap, whatever the old value says.
    let deny = repo
        .config_snapshot()
        .string("receive.denyDeleteCurrent")
        .map(|value| value.to_string());
    if command.new == ZERO
        && !matches!(deny.as_deref(), Some("ignore" | "warn" | "false"))
        && repo
            .head_name()
            .ok()
            .flatten()
            .is_some_and(|head| head.as_bstr() == command.name.as_str())
    {
        return Err(String::from("deletion of the current branch prohibited"));
    }
    if command.new != ZERO {
        let present = id_of(&command.new).is_some_and(|id| repo.find_object(id).is_ok());
        if !present {
            return Err(String::from("missing necessary objects"));
        }
    }
    let current = repo
        .try_find_reference(command.name.as_str())
        .ok()
        .flatten()
        .and_then(|found| found.target().try_id().map(|id| id.to_string()));
    // A BACKEND ERROR IS NEVER A STALE COMPARE: it was folded into `false`
    // here, which reported "is at X but expected X" for a failure that had
    // nothing to do with the old value. The fake fails loudly instead. A
    // LOST REF LOCK IS NOT A BACKEND ERROR: another writer holds the ref, and
    // receive-pack answers that push `cannot lock ref`, so the fake does too.
    let swapped = match batten::gitwrite::compare_and_swap_ref(
        &batten_ambient::host::current().unwrap_or_default(),
        bare,
        &command.name,
        &command.old,
        &command.new,
    ) {
        Ok(swapped) => swapped,
        Err(why)
            if why.chain().any(|cause| {
                cause
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|io| io.kind() == std::io::ErrorKind::AlreadyExists)
            }) =>
        {
            said.push(format!(
                "error: cannot lock ref '{}': Unable to create '{}.lock': File exists.\n",
                command.name, command.name
            ));
            return Err(String::from("failed to update ref"));
        }
        Err(why) => panic!(
            "the fake's compare-and-swap of {} failed: {why:#}",
            command.name
        ),
    };
    if swapped {
        return Ok(());
    }
    said.push(match current {
        Some(_) if command.old == ZERO => format!(
            "error: cannot lock ref '{}': reference already exists\n",
            command.name
        ),
        Some(current) => format!(
            "error: cannot lock ref '{}': is at {current} but expected {}\n",
            command.name, command.old
        ),
        None => format!(
            "error: cannot lock ref '{}': unable to resolve reference '{}'\n",
            command.name, command.name
        ),
    });
    Err(String::from("failed to update ref"))
}

/// Every object in `pack`, its ref-delta bases taken from the pack or, for a
/// thin pack, from the repository at `bare`; `None` for a pack that will not
/// read whole, trailer included, as `index-pack --fix-thin` refuses one.
fn objects_of(dir: &Path, pack: &[u8]) -> Option<Vec<Object>> {
    if pack.len() < 32 || &pack[..4] != b"PACK" {
        return None;
    }
    let (body, trailer) = pack.split_at(pack.len() - 20);
    let mut hasher = gix::hash::hasher(gix::hash::Kind::Sha1);
    hasher.update(body);
    if hasher.try_finalize().ok()?.as_slice() != trailer {
        return None;
    }
    let count = u32::from_be_bytes(body[8..12].try_into().ok()?);
    let repo = open(dir);
    let mut objects: Vec<Object> = Vec::new();
    let mut at_offset = BTreeMap::new();
    let mut cursor = 12;
    for _ in 0..count {
        let start = cursor;
        let mut byte = *body.get(cursor)?;
        cursor += 1;
        let number = (byte >> 4) & 7;
        let mut size = usize::from(byte & 0x0f);
        let mut shift = 4;
        while byte & 0x80 != 0 {
            byte = *body.get(cursor)?;
            cursor += 1;
            size |= usize::from(byte & 0x7f) << shift;
            shift += 7;
        }
        let base: Option<(ObjectKind, Vec<u8>)> = match number {
            6 => {
                let mut byte = *body.get(cursor)?;
                cursor += 1;
                let mut distance = usize::from(byte & 0x7f);
                while byte & 0x80 != 0 {
                    byte = *body.get(cursor)?;
                    cursor += 1;
                    distance = ((distance + 1) << 7) | usize::from(byte & 0x7f);
                }
                let index: usize = *at_offset.get(&start.checked_sub(distance)?)?;
                let base: &Object = objects.get(index)?;
                Some((base.kind, base.body.clone()))
            }
            7 => {
                let raw = body.get(cursor..cursor + 20)?;
                cursor += 20;
                let id = gix::ObjectId::from_bytes_or_panic(raw);
                if let Some(object) = objects.iter().find(|object| object.id == id) {
                    Some((object.kind, object.body.clone()))
                } else {
                    let found = repo.find_object(id).ok()?;
                    Some((found.kind, found.data.clone()))
                }
            }
            _ => None,
        };
        let mut inflated = Vec::with_capacity(size);
        let mut inflate = flate2::Decompress::new(true);
        let status = inflate
            .decompress_vec(
                &body[cursor..],
                &mut inflated,
                flate2::FlushDecompress::Finish,
            )
            .ok()?;
        if status != flate2::Status::StreamEnd || inflated.len() != size {
            return None;
        }
        cursor += usize::try_from(inflate.total_in()).ok()?;
        let (kind, data) = match base {
            Some((kind, base)) => (kind, patched(&base, &inflated)?),
            None => (
                match number {
                    1 => ObjectKind::Commit,
                    2 => ObjectKind::Tree,
                    3 => ObjectKind::Blob,
                    4 => ObjectKind::Tag,
                    _ => return None,
                },
                inflated,
            ),
        };
        at_offset.insert(start, objects.len());
        objects.push(lease::hashed(kind, data).ok()?);
    }
    (cursor == body.len()).then_some(objects)
}

/// A git delta's size header off `delta` at `cursor`.
fn delta_size(delta: &[u8], cursor: &mut usize) -> Option<usize> {
    let mut size = 0;
    let mut shift = 0;
    loop {
        let byte = *delta.get(*cursor)?;
        *cursor += 1;
        size |= usize::from(byte & 0x7f) << shift;
        shift += 7;
        if byte & 0x80 == 0 {
            return Some(size);
        }
    }
}

/// `base` with git delta `delta` applied.
fn patched(base: &[u8], delta: &[u8]) -> Option<Vec<u8>> {
    let mut cursor = 0;
    if delta_size(delta, &mut cursor)? != base.len() {
        return None;
    }
    let target = delta_size(delta, &mut cursor)?;
    let mut out = Vec::with_capacity(target);
    while cursor < delta.len() {
        let op = delta[cursor];
        cursor += 1;
        if op & 0x80 != 0 {
            let mut field = |bits: std::ops::Range<u8>| -> Option<usize> {
                let mut value = 0;
                for (shift, bit) in bits.enumerate() {
                    if op & (1 << bit) != 0 {
                        value |= usize::from(*delta.get(cursor)?) << (8 * shift);
                        cursor += 1;
                    }
                }
                Some(value)
            };
            let offset = field(0..4)?;
            let len = match field(4..7)? {
                0 => 0x10000,
                len => len,
            };
            out.extend_from_slice(base.get(offset..offset.checked_add(len)?)?);
        } else if op != 0 {
            let len = usize::from(op);
            out.extend_from_slice(delta.get(cursor..cursor + len)?);
            cursor += len;
        } else {
            return None;
        }
    }
    (out.len() == target).then_some(out)
}

/// The id `name` reads in the repository at `bare`, if it exists.
pub(crate) fn ref_id(bare: &Path, name: &str) -> Option<String> {
    open(bare)
        .try_find_reference(name)
        .ok()
        .flatten()
        .and_then(|mut found| found.peel_to_id().ok().map(|id| id.to_string()))
}

/// Write `objects` into the repository at `bare`, returning the last one's id.
pub(crate) fn written(bare: &Path, objects: &[Object]) -> String {
    batten::gitwrite::write_objects(
        &batten_ambient::host::current().unwrap_or_default(),
        bare,
        objects,
    )
    .expect("write the objects");
    objects.last().expect("an object").id.clone()
}

/// A commit over `tree` with `parents`, by `who` (name, email), written into
/// the repository at `bare`: its id.
pub(crate) fn commit(
    bare: &Path,
    tree: &str,
    parents: &[&str],
    who: (&str, &str),
    message: &str,
) -> String {
    use gix::objs::WriteTo as _;
    let signature = gix::actor::Signature {
        name: who.0.into(),
        email: who.1.into(),
        time: batten::git::utc_at(1_700_000_000),
    };
    let commit = gix::objs::Commit {
        tree: gix::ObjectId::from_hex(tree.as_bytes()).expect("a tree id"),
        parents: parents
            .iter()
            .map(|parent| gix::ObjectId::from_hex(parent.as_bytes()).expect("a parent id"))
            .collect(),
        author: signature.clone(),
        committer: signature,
        encoding: None,
        message: format!("{message}\n").into(),
        extra_headers: Vec::new(),
    };
    let mut body = Vec::new();
    commit.write_to(&mut body).expect("serialise the commit");
    written(
        bare,
        &[lease::hashed(ObjectKind::Commit, body).expect("hash the commit")],
    )
}

/// The subjects along `name`'s first-parent chain in the repository at `bare`,
/// newest first, as `git log --first-parent --format=%s` lists them.
pub(crate) fn first_parent_subjects(bare: &Path, name: &str) -> Vec<String> {
    let repo = open(bare);
    let mut next = ref_id(bare, name).and_then(|id| id_of(&id));
    let mut out = Vec::new();
    while let Some(id) = next {
        let object = repo.find_object(id).expect("a commit on the chain");
        let commit = gix::objs::CommitRef::from_bytes(&object.data, gix::hash::Kind::Sha1)
            .expect("a commit");
        out.push(commit.message().summary().to_string());
        next = commit.parents().next();
    }
    out
}

/// Every object `tip` reaches in `source` that the repository at `target` lacks,
/// copied into it, and `name` there moved to `tip`: a push's effect, in process.
pub(crate) fn push_effect(source: &Path, target: &Path, tip: &str, name: &str) {
    let objects: Vec<Object> = batten::git::objects_missing(
        &batten_ambient::host::current().unwrap_or_default(),
        source,
        target,
        tip,
    )
    .expect("the objects a push sends")
    .into_iter()
    .map(|raw| Object {
        id: raw.id,
        kind: raw.kind,
        body: raw.body,
    })
    .collect();
    batten::gitwrite::write_objects(
        &batten_ambient::host::current().unwrap_or_default(),
        target,
        &objects,
    )
    .expect("write the pushed objects");
    batten::gitwrite::set_ref(
        &batten_ambient::host::current().unwrap_or_default(),
        target,
        name,
        tip,
    )
    .expect("move the pushed ref");
}

/// THE ANSWERER'S OWN ROUND TRIP, in process: an advertisement of an empty
/// repository, a push into it, a stale push refused, a thin push resolved
/// against the repository, a fetch of the closure, a fetch given a have, and a
/// want that is no tip refused. Each fails by the answerer diverging from what
/// `batten_core::lease`'s client reads.
#[test]
fn advertises_receives_and_uploads_in_process() {
    let bare = crate::common::scratch("smart-http-round-trip").join("bare.git");
    batten::gitwrite::init_bare_on_main(&bare).unwrap();
    let url = "https://host/owner/state";
    let advertised = |service| {
        let at = format!(
            "{url}/info/refs?service={}",
            lease::Service::as_str(service)
        );
        lease::parse_advertisement(&answer(&bare, &at, b""), service).unwrap()
    };

    let empty = advertised(lease::Service::ReceivePack);
    assert!(empty.refs.is_empty(), "{:?}", empty.refs);
    assert!(empty.capabilities.iter().any(|cap| cap == "report-status"));
    assert!(
        !advertised(lease::Service::UploadPack)
            .capabilities
            .iter()
            .any(|cap| cap == "filter"),
        "filter is advertised only where uploadpack.allowFilter is set"
    );

    let blob = lease::hashed(ObjectKind::Blob, b"one\n".to_vec()).unwrap();
    let tree = lease::tree_object(&[("a".into(), blob.id.clone(), false)]).unwrap();
    let first = lease::parentless_commit(&tree.id, ("t", "t@localhost"), 1, "first").unwrap();
    let push = |old: &str, new: &str, pack: Vec<u8>| {
        let update = lease::Update {
            old: old.to_owned(),
            new: new.to_owned(),
            name: "refs/heads/main".to_owned(),
        };
        let body = lease::receive_pack_body(&update, &pack).unwrap();
        lease::parse_report(&answer(&bare, &format!("{url}/git-receive-pack"), &body)).unwrap()
    };
    let pack = lease::pack_of(&[blob.clone(), tree.clone(), first.clone()]).unwrap();
    assert_eq!(push(ZERO, &first.id, pack.clone()), lease::Outcome::Applied);
    assert_eq!(ref_id(&bare, "refs/heads/main"), Some(first.id.clone()));
    assert!(
        matches!(push(ZERO, &first.id, pack), lease::Outcome::Rejected { .. }),
        "a stale old value is refused"
    );

    // A THIN PUSH: the new tree is a ref delta against the one already held.
    let two = lease::hashed(ObjectKind::Blob, b"two\n".to_vec()).unwrap();
    let wider = lease::tree_object(&[
        ("a".into(), blob.id.clone(), false),
        ("b".into(), two.id.clone(), false),
    ])
    .unwrap();
    let second = lease::parentless_commit(&wider.id, ("t", "t@localhost"), 2, "second").unwrap();
    let bases = BTreeMap::from([(wider.id.clone(), (tree.id.clone(), tree.body.clone()))]);
    let thin = lease::thin_pack_of(&[two.clone(), wider.clone(), second.clone()], &bases).unwrap();
    assert_eq!(push(&first.id, &second.id, thin), lease::Outcome::Applied);
    assert_eq!(ref_id(&bare, "refs/heads/main"), Some(second.id.clone()));

    let fetch = |want: &str, have: Option<&str>| {
        let mut body = pkt(&format!("want {want} no-progress ofs-delta\n"));
        body.extend_from_slice(b"0000");
        if let Some(have) = have {
            body.extend(pkt(&format!("have {have}\n")));
        }
        body.extend(pkt("done\n"));
        answer(&bare, &format!("{url}/git-upload-pack"), &body)
    };
    let whole = fetch(&second.id, None);
    assert!(whole.starts_with(b"0008NAK\n"));
    let ids: HashSet<String> = lease::objects_in(&whole[8..])
        .unwrap()
        .into_iter()
        .map(|object| object.id)
        .collect();
    assert_eq!(
        ids,
        HashSet::from([
            second.id.clone(),
            wider.id.clone(),
            blob.id.clone(),
            two.id.clone()
        ])
    );
    let given = fetch(&second.id, Some(&first.id));
    let ack = format!("ACK {}\n", first.id);
    assert!(given.starts_with(&pkt(&ack)));
    let ids: HashSet<String> = lease::objects_in(&given[4 + ack.len()..])
        .unwrap()
        .into_iter()
        .map(|object| object.id)
        .collect();
    assert!(!ids.contains(&blob.id), "a have's closure is not resent");
    assert!(ids.contains(&two.id));
    assert!(
        String::from_utf8_lossy(&fetch(&first.id, None)).contains("ERR upload-pack: not our ref"),
        "a want that is no tip is refused"
    );
}

/// The `(name, id)` refs a ref advertisement lists, without the service
/// header or capabilities: what git and this answerer must agree on, where
/// the capability list and agent name differ by design.
fn advertised(body: &[u8]) -> Vec<(String, String)> {
    let mut refs = Vec::new();
    let mut at = 0;
    while at + 4 <= body.len() {
        let len = usize::from_str_radix(std::str::from_utf8(&body[at..at + 4]).expect("hex"), 16)
            .expect("a pkt-line length");
        if len < 4 {
            at += 4;
            continue;
        }
        let line = &body[at + 4..at + len];
        at += len;
        let line = line.split(|byte| *byte == 0).next().expect("a line");
        let line = String::from_utf8_lossy(line).trim_end().to_owned();
        if line.starts_with('#') {
            continue;
        }
        if let Some((id, name)) = line.split_once(' ') {
            refs.push((name.to_owned(), id.to_owned()));
        }
    }
    refs
}

/// Every ref under the bare repository `bare`, by name, with its id.
fn refs_of(bare: &Path) -> BTreeMap<String, String> {
    let repo = gix::open(bare).expect("open the bare repository");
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

// CONTRACT: smart_http
/// The `smart_http` fake's contract case: git's own server half
/// (`upload-pack`/`receive-pack --stateless-rpc`, run in
/// `smart_http_contract.sh`) and [`answer`] advertise the same refs for both
/// services, give byte-identical reports to the same compare-and-swap
/// requests (one that holds, one stale), and leave the same refs behind.
#[test]
fn the_smart_http_fake_answers_as_git_does() {
    let root = gix_testtools::scripted_fixture_writable("smart_http_contract.sh")
        .expect("real git builds the contract fixture");
    let root = root.path();
    let (origin, real) = (root.join("origin.git"), root.join("real.git"));
    let saved =
        |name: &str| batten::fsio::stream::source_bytes(root.join(name)).expect("a saved exchange");
    for service in ["git-upload-pack", "git-receive-pack"] {
        let real_advert = saved(&format!(
            "advertise-{}",
            service.trim_start_matches("git-").trim_end_matches("-pack")
        ));
        let fake_advert = answer(&origin, &format!("/r/info/refs?service={service}"), &[]);
        assert_eq!(
            advertised(&fake_advert),
            advertised(&real_advert),
            "{service}"
        );
    }
    // The last two cross a REAL pre-receive hook on the git side (AU12): one
    // push it lets through, one it declines; the fake's declared refusal
    // must answer both byte for byte.
    for request in [
        "delete-current",
        "delete-stale",
        "delete-head",
        "push-allowed",
        "push-declined",
    ] {
        let fake_reply = answer(&origin, "/r/git-receive-pack", &saved(request));
        assert_eq!(
            String::from_utf8_lossy(&fake_reply),
            String::from_utf8_lossy(&saved(&format!("{request}.reply"))),
            "{request}"
        );
    }
    assert_eq!(
        refs_of(&origin),
        refs_of(&real),
        "the same refs left behind"
    );
}
