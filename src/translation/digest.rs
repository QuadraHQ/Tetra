use sha2::{Digest as _, Sha256};

pub type Digest = [u8; 32];

const PIECE: usize = 4 << 20;
const MOST_THREADS: usize = 8;

pub fn of(bytes: &[u8]) -> Digest {
    let pieces: Vec<&[u8]> = bytes.chunks(PIECE).collect();
    let share = pieces.len().div_ceil(MOST_THREADS).max(1);
    let digests = std::thread::scope(|scope| {
        let threads: Vec<_> = pieces.chunks(share).map(|pieces| scope.spawn(|| pieces.iter().map(Sha256::digest).collect::<Vec<_>>())).collect();
        threads.into_iter().flat_map(|thread| thread.join().expect("hashing cannot fail")).collect::<Vec<_>>()
    });
    Sha256::digest(digests.concat()).into()
}

pub fn seal(identity: &Digest, contents: &[u8]) -> Digest {
    of_parts(&[identity, &of(contents)])
}

pub fn of_parts(parts: &[&[u8]]) -> Digest {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    hash.finalize().into()
}

pub fn short(digest: &Digest) -> String {
    digest[..8].iter().map(|byte| format!("{byte:02x}")).collect()
}
