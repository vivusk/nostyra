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
}

/// Everything by its path; the root is "/".
pub struct Nand {
    nodes: BTreeMap<String, Node>,
}

/// The longest file, for damaged programs.
const MOST_BYTES: usize = 512 << 20;

impl Default for Nand {
    fn default() -> Self {
        let root = Node {
            rights: Rights {
                modes: [3; 3],
                ..Rights::default()
            },
            data: None,
        };
        Self {
            nodes: BTreeMap::from([("/".to_owned(), root)]),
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

/// Names have up to twelve letters, paths up to 64.
fn is_valid(path: &str) -> bool {
    path.len() < 64
        && path.starts_with('/')
        && path[1..]
            .split('/')
            .all(|name| (1..=12).contains(&name.len()))
}

impl Nand {
    pub fn get(&self, path: &str) -> Option<&Node> {
        self.nodes.get(path)
    }

    pub fn get_mut(&mut self, path: &str) -> Option<&mut Node> {
        self.nodes.get_mut(path)
    }

    pub fn file(&self, path: &str) -> Option<&[u8]> {
        self.nodes.get(path)?.data.as_deref()
    }

    /// Makes an empty file, or a folder.
    pub fn make(&mut self, path: &str, rights: Rights, folder: bool) -> Result<(), Trouble> {
        if !is_valid(path) {
            return Err(Trouble::Invalid);
        }
        if self.nodes.contains_key(path) {
            return Err(Trouble::Exists);
        }
        match self.nodes.get(parent(path)) {
            Some(Node { data: None, .. }) => {}
            _ => return Err(Trouble::NotThere),
        }
        let data = (!folder).then(Vec::new);
        self.nodes.insert(path.to_owned(), Node { rights, data });
        Ok(())
    }

    /// Puts a file there with all folders above it.
    pub fn put(&mut self, path: &str, data: Vec<u8>) {
        let rights = Rights {
            modes: [3; 3],
            ..Rights::default()
        };
        for (at, _) in path.match_indices('/').skip(1) {
            // What is there already stays.
            let _ = self.make(&path[..at], rights, true);
        }
        let data = Some(data);
        self.nodes.insert(path.to_owned(), Node { rights, data });
    }

    pub fn write(&mut self, path: &str, at: usize, new: &[u8]) -> Result<(), Trouble> {
        let node = self.nodes.get_mut(path).ok_or(Trouble::NotThere)?;
        let data = node.data.as_mut().ok_or(Trouble::Invalid)?;
        let end = at.saturating_add(new.len());
        if end > MOST_BYTES {
            return Err(Trouble::Invalid);
        }
        if data.len() < end {
            data.resize(end, 0);
        }
        data[at..end].copy_from_slice(new);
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
        self.nodes.remove(path).ok_or(Trouble::NotThere)?;
        let below: Vec<String> = self.below(path).cloned().collect();
        for path in below {
            self.nodes.remove(&path);
        }
        Ok(())
    }

    /// Moves a file or a folder. A file that is there already gives way.
    pub fn rename(&mut self, from: &str, to: &str) -> Result<(), Trouble> {
        if from == to {
            return Ok(());
        }
        if !is_valid(to) || from == "/" || to.starts_with(&inside(from)) {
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
        let node = self.nodes.remove(from).ok_or(Trouble::NotThere)?;
        let start = inside(from).len();
        let below: Vec<String> = self.below(from).cloned().collect();
        for path in below {
            if let Some(node) = self.nodes.remove(&path) {
                self.nodes.insert(inside(to) + &path[start..], node);
            }
        }
        self.nodes.insert(to.to_owned(), node);
        Ok(())
    }

    /// Blocks of 16 KB and entries that a folder and all in it use.
    pub fn usage(&self, path: &str) -> [u32; 2] {
        let files = self.below(path).filter_map(|path| self.nodes.get(path));
        files.fold([0, 1], |[blocks, entries], node| {
            let bytes = node.data.as_ref().map_or(0, Vec::len);
            [blocks + bytes.div_ceil(0x4000) as u32, entries + 1]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_hold_files_and_move_with_them() {
        let mut nand = Nand::default();
        nand.put("/title/00010000/data/a.bin", vec![1; 0x4001]);
        nand.put("/title/00010000/data/b.bin", vec![2]);
        nand.put("/title/00010000/database", vec![3]);
        assert_eq!(nand.list("/title").ok(), Some(vec!["00010000"]));
        assert_eq!(
            nand.list("/title/00010000/data").ok(),
            Some(vec!["a.bin", "b.bin"])
        );
        assert_eq!(nand.usage("/title/00010000/data"), [3, 3]);
        assert!(nand.rename("/title/00010000/data", "/tmp/data").is_err());
        assert!(nand.make("/tmp", Rights::default(), true).is_ok());
        assert!(nand.rename("/title/00010000/data", "/tmp/data").is_ok());
        assert_eq!(nand.file("/tmp/data/b.bin"), Some(&[2][..]));
        assert_eq!(nand.list("/title/00010000").ok(), Some(vec!["database"]));
        assert!(nand.write("/tmp/data/b.bin", 3, &[9]).is_ok());
        assert_eq!(nand.file("/tmp/data/b.bin"), Some(&[2, 0, 0, 9][..]));
        assert!(nand.remove("/tmp").is_ok());
        assert!(nand.get("/tmp/data/b.bin").is_none());
    }

    #[test]
    fn strange_names_are_refused() {
        let mut nand = Nand::default();
        for path in ["", "a", "/", "//", "/a/", "/thirteen-long", "/no/folder"] {
            assert!(nand.make(path, Rights::default(), false).is_err(), "{path}");
        }
        assert!(nand.remove("/").is_err());
        assert!(nand.make("/a", Rights::default(), true).is_ok());
        assert!(nand.rename("/a", "/a/b").is_err());
    }
}
