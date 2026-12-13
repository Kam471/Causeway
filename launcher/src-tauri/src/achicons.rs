//! Achievement pictures: the 54 icons of github.com/Sumo1433/larp-achievements-icons (Rockstar artwork),
//! fetched once each into launcher\achievements\icons at a pinned commit and kept offline after.
//! They are never part of the repository or the release. A file is used only when it is a whole PNG and
//! its sha256 is the pinned one; anything else is deleted and counts as missing (the page draws its own badge).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::net;
use crate::rig::Paths;

const BASE: &str = "https://raw.githubusercontent.com/Sumo1433/larp-achievements-icons/cdadc53f458770228ace53a27ac4d2621a0ff538/icons";
/// a 128 px icon is about 35 KB
const MAX_BYTES: u64 = 256 * 1024;

/// sha256 of icons/1.png .. icons/54.png at the pinned commit
const SHA256: [&str; 54] = [
    "8ca398794057cd1fdb90a058296a0555024fa9d13b60916c17ab24573ab82b50",
    "99b1222518f56bb84b9084128d9b5c37821f1e7cb04b4c2a14a229cd26e31ef5",
    "b20b8790e391ed29534fd30fe80968b6b49b23ce4fa368458b6b50ed53ea6b52",
    "bab7f8d692bac40957fcd513a0141f30975af4d3903922db26b4be5574b6dc5d",
    "0a7774b89bd7a17649ce6dfcf94611498c121751ba8585dadbb7a5eca5d7a4e6",
    "8791679339b2202182ee6f972ee3151e04b51772f6ec0ee1502e1918bbd1fc44",
    "24b6484c6365a1391adbba2a93a3bbe00015154ce1db3f2fd202b886192da139",
    "b9a963a054eac345b2703245fdb717ceb2491484824d97f807dc3dbd0c9c23eb",
    "aa551db353b275f41f2dccc60576b9a66e1a35d2cf4774ca7c436bf419a02848",
    "e44c49651a95c3514c99cd56376520b6f3304f1a9504ff8d487dfb6131d1933a",
    "b19fcabd1269af7cac4d5c62412eb6894b518a96f2617446c33fb75d5e4b4ddb",
    "6932bc1596c8d57baed58d6a54fc28d8ed6ec84fc018d4713f70f4fa24e78947",
    "cf8510b8e32c5a2e177484da762d3b527bfb295a67d286e01483cb803f940fe5",
    "88422b66016d79cc8f17bc9adf5df834ed2934e1942c8bea1bf1724779e3c75b",
    "69346ef13d73101bf3a58f9d44d06acfd82b4da6f13fef613eb596cb3bd062a3",
    "4eabde5a00eaa62549e393826fbf3c8ee75be164f378540476779bae31dd2d80",
    "ddf0e24d6e363d46ca3c4fb3d6e926c519a60603060aab16deae54c0fd70e2a7",
    "20cf7da10b8bee345cd9652c93aaa809cb2bed5107348792d78b0b15954534d7",
    "db1a8e51ac67c17514fbf4af6c7aa9efd848f5eef80e49785366bd9c60839492",
    "86995f65f41ff78be7b81700d2f83ad04e97bb2123c9e98ff5df24dcdd115dbd",
    "53c05cc6c381fd4a1103eb8f0255c40e3bb7bff8d3eec398e89c1a5a726380f0",
    "2d26f54d7e07d7eab3847a762b78a61c621d4fb0fb71221db3b5e2f30254edb7",
    "b1a45962d921879071a6768b798585dc915362b5cb5ddb7ad29ed6e1e030f9df",
    "f9d8bf55c80d7a4f221d0b4496edcf40d121ab5dce6e14ea0902556df7392b92",
    "667d8425d45ec54dd161570728830f8c26705d1f146d94e779b32ddb00d60d09",
    "da773b23d1c009eed72c0a167ee1f9e2437e25d382c87fe5b9f1ae4164bf34b9",
    "b2c5762e17291fc2087379ca7ed217da7f89d4a6bc04ec0934a8aac1ea4aed13",
    "c7db06cf11bad7d38a036e86aa424dd78b24164e9b3edcc5062a35c309bb31e2",
    "1b59085241a281ec3b88b80d260b1e3e2e8f74656219f650d93e37b403bf87b6",
    "ca134a0437c8bdd90773878acc60afed42fb2a0ca22b77e5abc174dd088b8d23",
    "8ce83c44d76e3f71b565467a3a3b5262551207b64ee0a1f674fb1f3a429edb27",
    "32c9fc6bbff3350fe255456e8746864795505d6e1089f572d80ebd5100ab497d",
    "5a5cab10b0b8e19590188c839b506a41aac2f169dbfbf6cdbaf7826ebd2153d9",
    "f89c47b327f58771dd94c446df5f382bcd6268cc0c8f2d059ed52af248c56c53",
    "d7d2bd3c519d1a043575a54419d8f629eb35ab705add0ad4932c90289d50b475",
    "79513a8f09f20f41932627adf2a59c7789a34e028961f49bb2a6bcbf6f4fd0e8",
    "c693ac897add062fab9c7702271b4165b5c74c71d9a5255db1c9d036aaba2b47",
    "956d64530e1f66a093e3fcbdf17a5de9f19c99828af7f35dcec33c28c40c447e",
    "e86f5cab3786480b6d6f97cc9c0d8fd9a42a7ac371ded776d519025352f03c58",
    "0d8d16611adfc24f6eccac5c15b083d5aa447c61c1d0e3bbcd64d70501f3c7cc",
    "e289c504698b7849fe39798af861421fb4947acb2402bc047ff49e6cf6d3bc1c",
    "487c914ed5d4e4c97dfccfb2b8e1a58353e2172dc18ccbd6dc17ddaa5e149eb4",
    "7ea86f1c6ca12b0aef45bebbb5db7cc60709c04cec7a6912a85ae4f2c8c8c6bf",
    "65f5c53905609f36d63b791432b9a534a96ca95e16e9b9db41b4c26d601a95ca",
    "99bfe6e4dc7f97807b39c84e1d375b6820468ab1754668445e43be2447df02f5",
    "9c8ad78238d7129131e27189e0de0894963a4ed02beb4413ad449959a68296df",
    "7ff6c1edd0a1747edad9f6d340207a473d0a8854fa0a25137ad923f7367485c1",
    "33e0449f1a909c3393d560f795dd039056b46ca90e1e47d1aec31fe9850800c0",
    "78e79f5c167a6c18fcc5326782b50f531b26f25060c61ce80fc65d3eef5ca51d",
    "58a2186c86ab7de5e90aee0d15a709be16a02b19162aec536d4b1852b5043d0a",
    "cf53914e3f537a1af361c550e029f7b8396a57b3c34e6c3af965fdb7f4e6399a",
    "149c4c2cf482b8a318c2c4dbd32035804feeeb2aef01f71ca729b2c891cf12b8",
    "654f5693e8f347a7890830513f1c00cbf6e14d750302fe94b7ee831720e0540b",
    "2d75807e1ba7353c61764c31fd73267cc21982046749de7c75883fc6b6b003d3",
];

/// A whole PNG, 16 to 512 px a side, and nothing else.
pub fn icon_ok(b: &[u8]) -> bool {
    if b.len() < 100 || b.len() as u64 > MAX_BYTES || !b.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) || &b[12..16] != b"IHDR" {
        return false;
    }
    let w = u32::from_be_bytes([b[16], b[17], b[18], b[19]]);
    let h = u32::from_be_bytes([b[20], b[21], b[22], b[23]]);
    (16..=512).contains(&w) && (16..=512).contains(&h) && b.ends_with(&[0xae, 0x42, 0x60, 0x82])
}

/// The bytes are the pinned icon `id`: a whole PNG with the pinned sha256.
pub fn verify(id: u32, bytes: &[u8]) -> bool {
    let Some(want) = id.checked_sub(1).and_then(|i| SHA256.get(i as usize)) else { return false };
    icon_ok(bytes) && sha256_hex(bytes) == *want
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    net::hex(&Sha256::digest(bytes))
}

fn dir(paths: &Paths) -> PathBuf {
    paths.root.join("launcher").join("achievements").join("icons")
}

/// The verified bytes of one icon: from the cache, or downloaded when `download` is set.
/// `Err(true)` means the network failed (stop trying the rest); `Err(false)` this one is just unavailable.
fn fetch(dir: &Path, id: u32, download: bool) -> Result<Vec<u8>, bool> {
    let path = dir.join(format!("{id}.png"));
    if let Ok(b) = fs::read(&path) {
        if verify(id, &b) {
            return Ok(b);
        }
        let _ = fs::remove_file(&path);
    }
    if !download {
        return Err(false);
    }
    fs::create_dir_all(dir).map_err(|_| false)?;
    let tmp = dir.join(format!("{id}.png.new"));
    let got = net::download(&format!("{BASE}/{id}.png"), &tmp, MAX_BYTES, |_, _| {}, || false);
    let bytes = fs::read(&tmp).unwrap_or_default();
    let _ = fs::remove_file(&tmp);
    if got.is_err() {
        return Err(true);
    }
    if !verify(id, &bytes) {
        return Err(false);
    }
    fs::write(&path, &bytes).map_err(|_| false)?;
    Ok(bytes)
}

/// Every icon that is cached (and, when `download` is set, fetched first), as data: urls by id.
pub fn icons(paths: &Paths, download: bool) -> HashMap<u32, String> {
    let dir = dir(paths);
    let mut out = HashMap::new();
    for id in 1..=SHA256.len() as u32 {
        match fetch(&dir, id, download) {
            Ok(b) => {
                out.insert(id, format!("data:image/png;base64,{}", base64(&b)));
            }
            Err(true) => break,
            Err(false) => {}
        }
    }
    out
}

fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// a minimal PNG shape: signature, IHDR of w x h, padding, IEND
    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut b = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
        b.extend(w.to_be_bytes());
        b.extend(h.to_be_bytes());
        b.extend([0u8; 100]);
        b.extend([0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82]);
        b
    }

    #[test]
    fn png_check() {
        assert!(icon_ok(&png(128, 128)));
        assert!(!icon_ok(&png(8, 128)), "too small");
        assert!(!icon_ok(&png(128, 1024)), "too big");
        let mut cut = png(128, 128);
        cut.truncate(cut.len() - 4);
        assert!(!icon_ok(&cut), "truncated");
        assert!(!icon_ok(&[0xff, 0xd8, 0xff, 0xe0].repeat(60)), "jpeg");
        assert!(!icon_ok(b"<html><body>404: Not Found</body></html>"), "html");
        let mut big = png(128, 128);
        big.resize(MAX_BYTES as usize + 1, 0);
        big.extend([0xae, 0x42, 0x60, 0x82]);
        assert!(!icon_ok(&big), "over the size limit");
    }

    #[test]
    fn hash_check() {
        let p = png(128, 128);
        assert!(!verify(1, &p), "a well-formed png with the wrong hash");
        assert!(!verify(0, &p) && !verify(55, &p), "ids outside 1..54");
        assert_eq!(SHA256.len(), 54);
        assert!(SHA256.iter().all(|h| h.len() == 64 && h.bytes().all(|c| c.is_ascii_hexdigit())));
        let mut seen = std::collections::HashSet::new();
        assert!(SHA256.iter().all(|h| seen.insert(*h)), "no duplicate hashes");
    }

    #[test]
    fn base64_known() {
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"M"), "TQ==");
    }
}
