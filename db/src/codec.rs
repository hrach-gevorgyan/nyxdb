//! How a revision tree is stored: for each revision its id, its parent if it
//! has one, whether it is deleted, and its body. The layout is the one
//! bincode 1 wrote (varint lengths), kept byte for byte so older data reads.

#[derive(Debug, Default, PartialEq)]
pub struct StoredTree {
    pub nodes: Vec<(String, StoredNode)>,
}

#[derive(Debug, PartialEq)]
pub struct StoredNode {
    pub parent: Option<String>,
    pub deleted: bool,
    pub body: Vec<u8>,
}

/// Below 251 a length is one byte; 251, 252 and 253 announce 2, 4 and 8.
fn put_len(out: &mut Vec<u8>, n: usize) {
    let n = n as u64;
    if n < 251 {
        out.push(u8::try_from(n).expect("below 251"));
    } else if let Ok(n) = u16::try_from(n) {
        out.push(251);
        out.extend(n.to_le_bytes());
    } else if let Ok(n) = u32::try_from(n) {
        out.push(252);
        out.extend(n.to_le_bytes());
    } else {
        out.push(253);
        out.extend(n.to_le_bytes());
    }
}

fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    put_len(out, bytes.len());
    out.extend_from_slice(bytes);
}

pub fn encode(tree: &StoredTree) -> Vec<u8> {
    let mut out = Vec::new();
    put_len(&mut out, tree.nodes.len());
    for (rev, node) in &tree.nodes {
        put_bytes(&mut out, rev.as_bytes());
        out.push(u8::from(node.parent.is_some()));
        if let Some(parent) = &node.parent {
            put_bytes(&mut out, parent.as_bytes());
        }
        out.push(u8::from(node.deleted));
        put_bytes(&mut out, &node.body);
    }
    out
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let (head, rest) = self.0.split_at_checked(n).ok_or("ends early")?;
        self.0 = rest;
        Ok(head)
    }

    fn len(&mut self) -> Result<usize, String> {
        let width = match self.take(1)?[0] {
            small @ 0..=250 => return Ok(small as usize),
            251 => 2,
            252 => 4,
            253 => 8,
            other => return Err(format!("bad length byte {other}")),
        };
        let mut le = [0; 8];
        le[..width].copy_from_slice(self.take(width)?);
        usize::try_from(u64::from_le_bytes(le)).map_err(|e| e.to_string())
    }

    fn bytes(&mut self) -> Result<&'a [u8], String> {
        let n = self.len()?;
        self.take(n)
    }

    fn string(&mut self) -> Result<String, String> {
        String::from_utf8(self.bytes()?.to_vec()).map_err(|e| e.to_string())
    }

    fn flag(&mut self) -> Result<bool, String> {
        match self.take(1)?[0] {
            0 => Ok(false),
            1 => Ok(true),
            other => Err(format!("bad flag byte {other}")),
        }
    }
}

pub fn decode(bytes: &[u8]) -> Result<StoredTree, String> {
    let mut r = Reader(bytes);
    let mut nodes = Vec::new();
    for _ in 0..r.len()? {
        let rev = r.string()?;
        let parent = if r.flag()? { Some(r.string()?) } else { None };
        nodes.push((rev, StoredNode { parent, deleted: r.flag()?, body: r.bytes()?.to_vec() }));
    }
    if !r.0.is_empty() {
        return Err(format!("{} bytes too many", r.0.len()));
    }
    Ok(StoredTree { nodes })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> StoredTree {
        let node = |parent: Option<&str>, deleted, body: usize| StoredNode { parent: parent.map(String::from), deleted, body: vec![b'x'; body] };
        StoredTree { nodes: vec![("1-a".into(), node(None, false, 3)), ("2-b".into(), node(Some("1-a"), true, 0)), ("3-c".into(), node(Some("2-b"), false, 300))] }
    }

    #[test]
    fn the_layout_never_changes() {
        // What bincode 1.3 with varint encoding wrote (v0.1.8 and earlier).
        let mut expected = vec![3, 3, b'1', b'-', b'a', 0, 0, 3, b'x', b'x', b'x', 3, b'2', b'-', b'b', 1, 3, b'1', b'-', b'a', 1, 0];
        expected.extend([3, b'3', b'-', b'c', 1, 3, b'2', b'-', b'b', 0, 251, 44, 1]);
        expected.extend([b'x'; 300]);
        assert_eq!(encode(&sample()), expected);
        assert_eq!(decode(&expected).unwrap(), sample());
    }

    #[test]
    fn every_length_survives() {
        for n in [0, 1, 250, 251, 255, 256, 65_535, 65_536, 70_000] {
            let tree = StoredTree { nodes: vec![("1-a".into(), StoredNode { parent: None, deleted: false, body: vec![7; n] })] };
            assert_eq!(decode(&encode(&tree)).unwrap(), tree, "{n}");
        }
    }

    #[test]
    fn damage_is_an_error_not_a_panic() {
        let bytes = encode(&sample());
        for cut in 0..bytes.len() {
            assert!(decode(&bytes[..cut]).is_err(), "cut at {cut}");
        }
        for i in 0..bytes.len() {
            let mut bad = bytes.clone();
            bad[i] ^= 0xFF;
            let _ = decode(&bad);
        }
        assert!(decode(&[bytes, vec![0]].concat()).is_err());
        assert!(decode(&[253, 255, 255, 255, 255, 255, 255, 255, 255]).is_err());
    }
}
