mod ciphers;
mod parser;

use std::error;
use std::fmt;

use serde::Deserialize;

const HEAD_DATA: &[u8] = b"battlecatsultimate";

const OPEN_PASSWORD: &str = "";

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    InvalidHeader,
    InvalidLength,
    InvalidKeyLength,
    DecryptionFailed,
    PaddingError,
    InvalidJson,
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidHeader => write!(formatter, "Invalid BCU header signature"),
            Self::InvalidLength => write!(formatter, "Data slice is too short or malformed"),
            Self::InvalidKeyLength => write!(formatter, "Provided key must be exactly 16 bytes"),
            Self::DecryptionFailed => write!(formatter, "AES decryption failed"),
            Self::PaddingError => write!(formatter, "Block padding evaluation failed"),
            Self::InvalidJson => write!(formatter, "Decrypted JSON metadata is malformed"),
        }
    }
}

impl error::Error for Error {}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FileDescriptor {
    pub path: String,
    pub size: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PackDescriptor {
    pub files: Vec<FileDescriptor>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedFile {
    pub path: String,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pack {
    pub metadata: PackDescriptor,
    pub files: Vec<ExtractedFile>,
}

pub fn extract_password_checksum(data: &[u8], is_multi: bool) -> Result<[u8; 16], Error> {
    let expected_header = ciphers::md5_hash(HEAD_DATA);

    let (header, remainder) = parser::take_array::<16>(data)?;
    if header != expected_header {
        return Err(Error::InvalidHeader);
    }

    if !is_multi {
        let (hash, _remainder) = parser::take_array::<16>(remainder)?;
        return Ok(hash);
    }

    let (json_size, remainder) = parser::take_u32(remainder)?;
    let (_json_data, remainder) = parser::take_bytes(remainder, json_size as usize)?;

    let (inner_header, remainder) = parser::take_array::<16>(remainder)?;
    if inner_header != expected_header {
        return Err(Error::InvalidHeader);
    }

    let (hash, _remainder) = parser::take_array::<16>(remainder)?;

    Ok(hash)
}

pub fn derive_decryption_key(password: &str) -> [u8; 16] {
    ciphers::md5_hash(password.as_bytes())
}

pub fn protected(checksum: &[u8; 16]) -> bool {
    *checksum != derive_decryption_key(OPEN_PASSWORD)
}

pub fn unlocks(password: &str, checksum: &[u8; 16]) -> bool {
    derive_decryption_key(password) == *checksum
}

pub fn decrypt(data: &[u8], key: &[u8; 16]) -> Result<Pack, Error> {
    let expected_header = ciphers::md5_hash(HEAD_DATA);
    let expected_iv = ciphers::md5_hash(HEAD_DATA);

    let (header, remainder) = parser::take_array::<16>(data)?;
    if header != expected_header {
        return Err(Error::InvalidHeader);
    }

    let (_hash, remainder) = parser::take_array::<16>(remainder)?;

    let (desc_size, remainder) = parser::take_u32(remainder)?;
    let desc_size_usize = desc_size as usize;
    let enc_desc_size = ciphers::regulate(desc_size_usize);

    let (enc_desc, mut stream) = parser::take_bytes(remainder, enc_desc_size)?;

    let mut dec_desc = ciphers::decrypt_chunk(enc_desc, key, &expected_iv)?;
    dec_desc.truncate(desc_size_usize);

    let Ok(metadata) = serde_json::from_slice::<PackDescriptor>(&dec_desc) else {
        return Err(Error::InvalidJson);
    };

    let mut files = Vec::with_capacity(metadata.files.len());

    for descriptor in &metadata.files {
        let enc_size = ciphers::regulate(descriptor.size);

        let (enc_chunk, next_stream) = parser::take_bytes(stream, enc_size)?;
        stream = next_stream;

        let mut dec_chunk = ciphers::decrypt_chunk(enc_chunk, key, &expected_iv)?;
        dec_chunk.truncate(descriptor.size);

        files.push(ExtractedFile {
            path: descriptor.path.clone(),
            data: dec_chunk,
        });
    }

    Ok(Pack {
        metadata,
        files,
    })
}

#[cfg(test)]
mod tests {
    use aes::Aes128;
    use block_padding::NoPadding;
    use cbc::Encryptor;
    use cipher::{BlockModeEncrypt, KeyIvInit};

    use super::*;

    fn sealed(bytes: &[u8], key: &[u8; 16]) -> Vec<u8> {
        let vector = ciphers::md5_hash(HEAD_DATA);
        let mut buffer = bytes.to_vec();

        buffer.resize(ciphers::regulate(bytes.len()), 0);

        let length = buffer.len();

        Encryptor::<Aes128>::new(key.into(), (&vector).into())
            .encrypt_padded::<NoPadding>(&mut buffer, length)
            .expect("whole blocks")
            .to_vec()
    }

    fn pack(password: &str, files: &[(&str, &[u8])]) -> Vec<u8> {
        let key = derive_decryption_key(password);
        let listed: Vec<String> = files
            .iter()
            .map(|(path, data)| format!(r#"{{"path":"{}","size":{},"offset":0}}"#, path, data.len()))
            .collect();
        let descriptor = format!(r#"{{"desc":{{"id":"abc"}},"files":[{}]}}"#, listed.join(","));

        let mut packed = ciphers::md5_hash(HEAD_DATA).to_vec();

        packed.extend_from_slice(&key);
        packed.extend_from_slice(&(descriptor.len() as u32).to_le_bytes());
        packed.extend(sealed(descriptor.as_bytes(), &key));

        for (_, data) in files {
            packed.extend(sealed(data, &key));
        }

        packed
    }

    // The header holds the hash of the password, and that hash is the key. A pack saved
    // with no password hashes the empty string.
    #[test]
    fn a_pack_opens_with_its_own_password_and_says_when_it_has_one() {
        let files: [(&str, &[u8]); 2] = [("./pack.json", b"{}"), ("./animations/dog/mamodel.txt", b"[mamodel]\n3\n0\n1000,3600,1000\n0\n")];
        let locked = pack("nyanko", &files);
        let checksum = extract_password_checksum(&locked, false).expect("a header");

        assert!(protected(&checksum));
        assert!(unlocks("nyanko", &checksum));
        assert!(!unlocks("", &checksum));
        assert!(!unlocks("Nyanko", &checksum));

        let opened = decrypt(&locked, &derive_decryption_key("nyanko")).expect("opened");

        assert_eq!(opened.files.len(), 2);
        assert_eq!(opened.files[1].path, "./animations/dog/mamodel.txt");
        assert_eq!(opened.files[1].data, files[1].1);

        let open = pack("", &files);
        let checksum = extract_password_checksum(&open, false).expect("a header");

        assert!(!protected(&checksum));
        assert!(unlocks("", &checksum));
    }

    #[test]
    fn a_file_that_is_not_a_pack_is_refused_at_its_header() {
        assert_eq!(extract_password_checksum(b"PK\x03\x04 this is a zip, not a pack at all", false), Err(Error::InvalidHeader));
        assert_eq!(extract_password_checksum(b"short", false), Err(Error::InvalidLength));
    }
}
