//! The console's own flash memory, as a tree of files. Nothing in it comes from a console: what
//! programs need to find is made in `settings`.

use std::collections::BTreeMap;

/// Everything there is to know about a file or a folder but its contents.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rights {
    pub owner: u32,
    pub group: u16,
    /// What the owner, the group and everybody else may do: 1 reading, 2 writing.
    pub modes: [u8; 3],
    pub attributes: u8,
}

impl Rights {
    /// Everybody may do everything.
    pub const ALL: Self = Self {
        owner: 0,
        group: 0,
        modes: [3; 3],
        attributes: 0,
    };
}

#[derive(Clone, Debug)]
pub struct Node {
    pub rights: Rights,
    /// `None`: a folder.
    pub data: Option<Vec<u8>>,
}

#[derive(Debug)]
pub enum Trouble {
    Invalid,
    Exists,
    NotThere,
    NotEmpty,
    /// Too many files and folders, or too much in them.
    NoNames,
    NoBlocks,
    TooDeep,
}

/// What a file may be opened for, as in [`Rights::modes`].
pub const READS: u32 = 1;
pub const WRITES: u32 = 2;

/// How many blocks there are for files, and how many files and folders there may be.
pub const BLOCKS: u32 = 0x7EC0;
pub const NAMES: u32 = 0x17FF;
const BLOCK_BYTES: usize = 0x4000;
/// Folders in each other.
const MOST_DEPTH: usize = 8;

/// Everything by its path; the root is "/".
pub struct Nand {
    nodes: BTreeMap<String, Node>,
    /// All blocks that files use.
    blocks: u32,
    /// Goes up with every change.
    changes: u32,
}

fn blocks(bytes: usize) -> u32 {
    bytes.div_ceil(BLOCK_BYTES) as u32
}

impl Default for Nand {
    fn default() -> Self {
        let root = Node {
            rights: Rights::ALL,
            data: None,
        };
        Self {
            nodes: BTreeMap::from([("/".to_owned(), root)]),
            blocks: 0,
            changes: 0,
        }
    }
}

fn parent(path: &str) -> &str {
    match path.rfind('/') {
        Some(0) | None => "/",
        Some(at) => &path[..at],
    }
}

/// What the names of everything inside a folder begin with.
fn inside(path: &str) -> String {
    format!("{}/", path.trim_end_matches('/'))
}

/// Whether a path is that file or folder, or in it.
pub fn is_within(path: &str, folder: &str) -> bool {
    let rest = path.strip_prefix(folder.trim_end_matches('/'));
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Names have up to twelve letters, paths up to 63. Only letters that are the same everywhere,
/// so that a text has as many bytes as the program's.
fn check(path: &str) -> Result<(), Trouble> {
    let names = path.strip_prefix('/').ok_or(Trouble::Invalid)?.split('/');
    let is_name = |name: &str| {
        (1..=12).contains(&name.len()) && name.bytes().all(|byte| matches!(byte, b' '..=b'~'))
    };
    if path.len() > 63 || !names.clone().all(is_name) {
        return Err(Trouble::Invalid);
    }
    if names.count() > MOST_DEPTH + 1 {
        return Err(Trouble::TooDeep);
    }
    Ok(())
}

impl Nand {
    pub fn get(&self, path: &str) -> Option<&Node> {
        self.nodes.get(path)
    }

    pub fn set_rights(&mut self, path: &str, rights: Rights) -> Result<(), Trouble> {
        self.nodes.get_mut(path).ok_or(Trouble::NotThere)?.rights = rights;
        self.changes = self.changes.wrapping_add(1);
        Ok(())
    }

    /// Another number each time that something has changed.
    pub fn changes(&self) -> u32 {
        self.changes
    }

    /// Takes the place of another memory, which counts as a change.
    pub fn follow(&mut self, other: &Self) {
        self.changes = other.changes.wrapping_add(1);
    }

    pub fn file(&self, path: &str) -> Option<&[u8]> {
        self.nodes.get(path)?.data.as_deref()
    }

    /// Everything in a folder, by the whole paths. The folder's name ends with a slash.
    pub fn within<'a>(&'a self, folder: &'a str) -> impl Iterator<Item = (&'a str, &'a Node)> {
        let nodes = self.nodes.range(folder.to_owned()..);
        nodes
            .take_while(move |(path, _)| path.starts_with(folder))
            .filter(move |(path, _)| path.len() > folder.len())
            .map(|(path, node)| (&path[..], node))
    }

    /// Replaces a folder by the one of another memory. `false` if there is no room for it; then
    /// nothing has changed.
    pub fn take_over(&mut self, folder: &str, mut from: Self) -> bool {
        let used = |nand: &Self| nand.usage(folder);
        let ([old, old_names], [new, new_names]) = (used(self), used(&from));
        let names = self.nodes.len() as u32 - old_names + new_names;
        if self.blocks - old + new > BLOCKS || names > NAMES {
            return false;
        }
        let start = inside(folder);
        let gone: Vec<String> = self.below(folder).cloned().collect();
        gone.iter().for_each(|path| self.take(path));
        let mut nodes = from.nodes.split_off(&start);
        nodes.retain(|path, _| path.starts_with(&start));
        self.nodes.append(&mut nodes);
        self.blocks += new;
        self.changes = self.changes.wrapping_add(1);
        true
    }

    /// Makes an empty file, or a folder.
    pub fn make(&mut self, path: &str, rights: Rights, folder: bool) -> Result<(), Trouble> {
        check(path)?;
        if self.nodes.contains_key(path) {
            return Err(Trouble::Exists);
        }
        if self.nodes.len() >= NAMES as usize {
            return Err(Trouble::NoNames);
        }
        match self.nodes.get(parent(path)) {
            Some(Node { data: None, .. }) => {}
            _ => return Err(Trouble::NotThere),
        }
        let data = (!folder).then(Vec::new);
        self.nodes.insert(path.to_owned(), Node { rights, data });
        self.changes = self.changes.wrapping_add(1);
        Ok(())
    }

    /// Makes a folder with all folders above it. What is there already stays.
    pub fn make_all(&mut self, path: &str) {
        let ends = path.match_indices('/').skip(1).map(|(at, _)| at);
        for end in ends.chain([path.len()]) {
            let _ = self.make(&path[..end], Rights::ALL, true);
        }
    }

    /// Puts a file there with all folders above it.
    pub fn put(&mut self, path: &str, rights: Rights, data: &[u8]) -> Result<(), Trouble> {
        check(path)?;
        self.make_all(parent(path));
        match self.make(path, rights, false) {
            Ok(()) | Err(Trouble::Exists) => {}
            Err(trouble) => return Err(trouble),
        }
        self.set_rights(path, rights)?;
        self.write(path, 0, data)
    }

    pub fn write(&mut self, path: &str, at: usize, new: &[u8]) -> Result<(), Trouble> {
        let node = self.nodes.get_mut(path).ok_or(Trouble::NotThere)?;
        let data = node.data.as_mut().ok_or(Trouble::Invalid)?;
        let end = at.saturating_add(new.len());
        if data.len() < end {
            let others = self.blocks - blocks(data.len());
            if end.div_ceil(BLOCK_BYTES) > (BLOCKS - others) as usize {
                return Err(Trouble::NoBlocks);
            }
            self.blocks = others + blocks(end);
            data.resize(end, 0);
        }
        data[at..end].copy_from_slice(new);
        self.changes = self.changes.wrapping_add(1);
        Ok(())
    }

    /// The names of what is in a folder.
    pub fn list(&self, path: &str) -> Result<Vec<&str>, Trouble> {
        match self.nodes.get(path) {
            None => return Err(Trouble::NotThere),
            Some(Node { data: Some(_), .. }) => return Err(Trouble::Invalid),
            Some(_) => {}
        }
        let start = inside(path).len();
        let below = self.below(path).map(|path| &path[start..]);
        Ok(below
            .filter(|name| !name.is_empty() && !name.contains('/'))
            .collect())
    }

    /// The paths of everything in a folder and its folders.
    fn below(&self, path: &str) -> impl Iterator<Item = &String> + use<'_> {
        let start = inside(path);
        let from = self.nodes.range(start.clone()..);
        from.map(|(path, _)| path)
            .take_while(move |path| path.starts_with(&start))
    }

    /// Removes a file, or a folder with all that is in it.
    pub fn remove(&mut self, path: &str) -> Result<(), Trouble> {
        if path == "/" {
            return Err(Trouble::Invalid);
        }
        if !self.nodes.contains_key(path) {
            return Err(Trouble::NotThere);
        }
        let mut gone: Vec<String> = self.below(path).cloned().collect();
        gone.push(path.to_owned());
        for path in gone {
            self.take(&path);
        }
        self.changes = self.changes.wrapping_add(1);
        Ok(())
    }

    fn take(&mut self, path: &str) {
        let node = self.nodes.remove(path);
        if let Some(Node {
            data: Some(old), ..
        }) = node
        {
            self.blocks -= blocks(old.len());
        }
    }

    /// Moves a file or a folder. A file that is there already gives way.
    pub fn rename(&mut self, from: &str, to: &str) -> Result<(), Trouble> {
        if from == to {
            return Ok(());
        }
        check(to)?;
        if from == "/" || is_within(to, from) {
            return Err(Trouble::Invalid);
        }
        if !matches!(self.nodes.get(parent(to)), Some(Node { data: None, .. })) {
            return Err(Trouble::NotThere);
        }
        if self.nodes.get(to).is_some_and(|node| node.data.is_none())
            && self.below(to).next().is_some()
        {
            return Err(Trouble::NotEmpty);
        }
        if !self.nodes.contains_key(from) {
            return Err(Trouble::NotThere);
        }
        let mut moved: Vec<String> = self.below(from).cloned().collect();
        moved.push(from.to_owned());
        let place = |path: &str| to.to_owned() + &path[from.len()..];
        // All of them have to fit in their new places.
        moved.iter().try_for_each(|path| check(&place(path)))?;
        self.take(to);
        for path in moved {
            if let Some(node) = self.nodes.remove(&path) {
                self.nodes.insert(place(&path), node);
            }
        }
        self.changes = self.changes.wrapping_add(1);
        Ok(())
    }

    /// Blocks of 16 KB and entries that a folder and all in it use.
    pub fn usage(&self, path: &str) -> [u32; 2] {
        let files = self.below(path).filter_map(|path| self.nodes.get(path));
        files.fold([0, 1], |[count, entries], node| {
            let bytes = node.data.as_ref().map_or(0, Vec::len);
            [count + blocks(bytes), entries + 1]
        })
    }
}

#[cfg(test)]
#[path = "nand_tests.rs"]
mod tests;
