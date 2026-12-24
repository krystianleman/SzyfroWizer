//! Opublikowane wektory testowe. Wartości skopiowane skryptem z plików testowych bibliotek
//! w rejestrze cargo (nazwa skrzynki przy każdym zestawie); pierwotne źródło podane obok.
//! NOT_RUN: ML-KEM-768 (FIPS 203) - zgodność z wektorami sprawdza sama skrzynka `ml-kem`, nie my.
use super::*;

pub fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn blok<C>(k: &[u8], b: &[u8]) -> Vec<u8>
where
    C: ctr::cipher::BlockCipherEncrypt + KeyInit + ctr::cipher::BlockSizeUser<BlockSize = aes_gcm::aead::consts::U16>,
{
    let mut b: [u8; 16] = b.try_into().unwrap();
    <C as KeyInit>::new_from_slice(k).unwrap().encrypt_block((&mut b).into());
    b.to_vec()
}

/// (klucz, nonce, tekst, aad, szyfrogram + podpis)
type Wektor = (&'static str, &'static str, &'static str, &'static str, &'static str);

fn aead<C: Aead + KeyInit>(w: &Wektor) {
    let c = <C as KeyInit>::new_from_slice(&hex(w.0)).unwrap();
    let n = aes_gcm::aead::Nonce::<C>::try_from(&hex(w.1)[..]).unwrap();
    let (tekst, aad, szyfr) = (hex(w.2), hex(w.3), hex(w.4));
    assert_eq!(c.encrypt(&n, Payload { msg: &tekst, aad: &aad }).unwrap(), szyfr);
    assert_eq!(c.decrypt(&n, Payload { msg: &szyfr, aad: &aad }).unwrap(), tekst);
    let mut z = szyfr;
    *z.last_mut().unwrap() ^= 1;
    assert!(c.decrypt(&n, Payload { msg: &z, aad: &aad }).is_err());
}

/// Wektory z zerową dolną połową bloku pasują wprost do naszego trybu CTR
/// (IV = numer bloku | zera), więc sprawdzają też `strumien`, nie tylko bibliotekę.
fn przez_strumien(szyfr: Szyfr, klucz: &[u8], tekst: &[u8], oczekiwane: &[u8]) -> bool {
    if tekst[8..] != [0; 8] {
        return false;
    }
    let mut d = vec![0u8; 16];
    let id = u64::from_be_bytes(tekst[..8].try_into().unwrap());
    strumien(Warstwa { szyfr, bity: klucz.len() as u16 * 8 }, klucz, id, &mut d).unwrap();
    assert_eq!(d, oczekiwane, "{szyfr:?} CTR");
    true
}

/// Projekt NESSIE, Serpent-{128,192,256}-128.verified.test-vectors
/// <http://www.cs.technion.ac.il/~biham/Reports/Serpent/> (skrzynka serpent 0.6.0, tests/data).
/// (klucz, tekst, szyfrogram)
const SERPENT: &[(&str, &str, &str)] = &[
    ("80000000000000000000000000000000", "00000000000000000000000000000000", "264e5481eff42a4606abda06c0bfda3d"),
    ("40000000000000000000000000000000", "00000000000000000000000000000000", "4a231b3bc727993407ac6ec8350e8524"),
    ("00000000000000000000000000000000", "20000000000000000000000000000000", "8f773194b78ef2b2740237ef12d08608"),
    ("2c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2c", "2c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2c", "5699bdb2ffafb2d259362efd804797e8"),
    ("000102030405060708090a0b0c0d0e0f", "00112233445566778899aabbccddeeff", "563e2cf8740a27c164804560391e9b27"),
    ("2bd6459f82c5b300952c49104881ff48", "ea024714ad5c4d84ea024714ad5c4d84", "92d7f8ef2c36c53409f275902f06539f"),
    ("800000000000000000000000000000000000000000000000", "00000000000000000000000000000000", "9e274ead9b737bb21efcfca548602689"),
    ("400000000000000000000000000000000000000000000000", "00000000000000000000000000000000", "92fc8e510399e46a041bf365e7b3ae82"),
    ("000000000000000000000000000000002000000000000000", "00000000000000000000000000000000", "456c1be9acefa86afb9742ab867692b1"),
    ("000000000000000000000000000000000000000000000000", "00000000000000000000000000080000", "befc19fd8a41103b6892ad4a3cb08122"),
    ("000102030405060708090a0b0c0d0e0f1011121314151617", "00112233445566778899aabbccddeeff", "6ab816c82de53b93005008afa2246a02"),
    ("2bd6459f82c5b300952c49104881ff482bd6459f82c5b300", "ea024714ad5c4d84ea024714ad5c4d84", "827b18c2678a239dfc5512842000e204"),
    ("8000000000000000000000000000000000000000000000000000000000000000", "00000000000000000000000000000000", "a223aa1288463c0e2be38ebd825616c0"),
    ("4000000000000000000000000000000000000000000000000000000000000000", "00000000000000000000000000000000", "eae1d405570174df7df2f9966d509159"),
    ("0000000000000000000000000000000020000000000000000000000000000000", "00000000000000000000000000000000", "c2441bb36c7b7977b0e6eed5aed1be09"),
    ("0000000000000000000000000000000000000000000000000000000000000000", "00000000000800000000000000000000", "aeca2c8c0ca8b6f0ef594a13c85e83cf"),
    ("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f", "00112233445566778899aabbccddeeff", "2868b7a2d28ecd5e4fdefac3c4330074"),
    ("2bd6459f82c5b300952c49104881ff482bd6459f82c5b300952c49104881ff48", "ea024714ad5c4d84ea024714ad5c4d84", "3e507730776b93fdea661235e1dd99f0"),
];

#[test]
fn serpent_nessie() {
    let mut ctr = 0;
    for (k, p, c) in SERPENT {
        let (k, p, c) = (hex(k), hex(p), hex(c));
        assert_eq!(blok::<serpent::Serpent>(&k, &p), c);
        ctr += przez_strumien(Serpent, &k, &p, &c) as u32;
    }
    assert!(ctr >= 9, "CTR: {ctr}");
}

/// Autorzy Twofisha, tabela ECB (ecb_tbl.txt, <https://www.schneier.com/academic/twofish/>):
/// przebiegi 1-5 i 48, klucz i tekst każdego z poprzednich wyników (skrzynka twofish 0.8.0, tests/mod.rs).
const TWOFISH: &[(usize, [&str; 6])] = &[
    (16, ["9f589f5cf6122c32b6bfec2f2ae8c35a", "d491db16e7b1c39e86cb086b789f5419", "019f9809de1711858faac3a3ba20fbc3", "6363977de839486297e661c6c9d668eb", "816d5bd0fae35342bf2a7412c246f752", "6b459286f3ffd28d49f15b1581b08e42"]),
    (24, ["efa71f788965bd4453f860178fc19101", "88b2b2706b105e36b446bb6d731a1e88", "39da69d6ba4997d585b6dc073ca341b2", "182b02d81497ea45f9daacdc29193a65", "7aff7a70ca2ff28ac31dd8ae5daaab63", "f0ab73301125fa21ef70be5385fb76b6"]),
    (32, ["57ff739d4dc92c1bd7fc01700cc8216f", "d43bb7556ea32e46f2a282b7d45b4e0d", "90afe91bb288544f2c32dc239b2635e6", "6cb4561c40bf0a9705931cb6d408e7fa", "3059d6d61753b958d92f4781c8640e58", "431058f4dbc7f734da4f02f04cc4f459"]),
];

#[test]
fn twofish_ecb_tbl() {
    for (dl, w) in TWOFISH {
        let (mut k, mut p) = (vec![0u8; *dl], vec![0u8; 16]);
        for i in 1..=48 {
            let c = blok::<twofish::Twofish>(&k, &p);
            if let Some(nr) = [1, 2, 3, 4, 5, 48].iter().position(|&x| x == i) {
                assert_eq!(c, hex(w[nr]), "klucz {dl}, przebieg {i}");
            }
            if i == 1 {
                assert!(przez_strumien(Twofish, &k, &p, &c));
            }
            let (l, r) = k.split_at_mut(16);
            r.copy_from_slice(&l[..dl - 16]);
            l.copy_from_slice(&p);
            p = c;
        }
    }
}

/// NIST CAVP, gcmEncryptExtIV128.rsp i gcmEncryptExtIV256.rsp
/// <https://csrc.nist.gov/Projects/cryptographic-algorithm-validation-program/CAVP-TESTING-BLOCK-CIPHER-MODES>
/// (skrzynka aes-gcm 0.11.1, tests). AES-192-GCM: NOT_RUN, skrzynka nie ma tych wektorów.
const AES_GCM: &[Wektor] = &[
    ("ca47248ac0b6f8372a97ac43508308ed", "ffd2b598feabc9019262d2be", "", "", "60d20404af527d248d893ae495707d1a"),
    ("c939cc13397c1d37de6ae0e1cb7c423c", "b3d8cc017cbb89b39e0f67e2", "c3b3c41f113a31b73d9a5cd432103069", "24825602bd12a984e0092d3e448eda5f", "93fe7d9e9bfd10348a5606e5cafa73540032a1dc85f1c9786925a2e71d8272dd"),
    ("55c8bcb0021090e4b2c785c79cb966b8", "5e9f1313282f73d7ffb92837", "2d7c1b689189bbfa2be26ad5c1f296dee4c0f61456ffc94cf8e70aad0f09d0608c4115aa6ed5eba93ed5820b3f3426bbf4d64a", "f7e14a57e3bb6b99866b90573d7bc355baeb7ac347e43d0b65d97ecc2eb9c772401a8e3c7e9e2871c2b79579d44c139e62c33b42a9e0c87686960009d659d5e3874e168c334b6650c6d36168633757a7c20764232ce94a0de1a5", "ba59002df3394c5b80983519dc163eca5c44df80f8c4c4e15d3ff73f13c170c80a59d87a2165a7b450be01031a8e41c505c89f28418c564731bddf3d504d8ed32e66ee"),
    ("5fe0861cdc2690ce69b3658c7f26f8458eec1c9243c5ba0845305d897e96ca0f", "770ac1a5a3d476d5d96944a1", "", "", "196d691e1047093ca4b3d2ef4baba216"),
    ("92e11dcdaa866f5ce790fd24501f92509aacf4cb8b1339d50c9c1240935dd08b", "ac93a1a6145299bde902f21a", "2d71bcfa914e4ac045b2aa60955fad24", "1e0889016f67601c8ebea4943bc23ad6", "8995ae2e6df3dbf96fac7b7137bae67feca5aa77d51d4a0a14d9c51e1da474ab"),
    ("6be7f4d18ff0fbdd9b3b3cacaba4629a0c617387079add62f6ce1584b33faad1", "fda568c9cb13d9c176bcef03", "4df668e99d5068604a48bcca5baa8245435928558a83d68d7b0b081861224e9bd39ea8f2d55a635949e66c6f6a7ff5cc34dd94", "11ebeb97dd4a9925c1fbe2b9af77392058d2d971e42db15da39f090d7bc132573c34bf7d92a2d72dc66ee6840c3ff07985b8976ee8d8f36bf47ae330b899fdc60652dd5a23c45f3680f11951f019e0697c8acfcaa95f01b9c7dd", "488b40ad594e1845ccdd9e9467fc5e1afbbfde34e57d45bfcd30b61cc326d57fe8e3f31a39cdebf00f60bbd2c3cdf69f756eff3bf3fbab9b48486fd08a5552604df639"),
];

#[test]
fn aes_gcm_cavp() {
    for w in AES_GCM {
        match w.0.len() {
            32 => aead::<aes_gcm::Aes128Gcm>(w),
            64 => aead::<aes_gcm::Aes256Gcm>(w),
            x => panic!("długość klucza {x}"),
        }
    }
}

/// RFC 8452, dodatek C.2 (skrzynka aes-gcm-siv 0.12.1, tests/aes256gcmsiv.rs)
const AES_GCM_SIV: &[Wektor] = &[
    ("0100000000000000000000000000000000000000000000000000000000000000", "030000000000000000000000", "0200000000000000", "01", "1de22967237a813291213f267e3b452f02d01ae33e4ec854"),
    ("3c535de192eaed3822a2fbbe2ca9dfc88255e14a661b8aa82cc54236093bbc23", "688089e55540db1872504e1c", "ced532ce4159b035277d4dfbb7db62968b13cd4eec", "734320ccc9d9bbbb19cb81b2af4ecbc3e72834321f7aa0f70b7282b4f33df23f167541", "626660c26ea6612fb17ad91e8e767639edd6c9faee9d6c7029675b89eaf4ba1ded1a286594"),
];

#[test]
fn aes_gcm_siv_rfc8452() {
    AES_GCM_SIV.iter().for_each(aead::<aes_gcm_siv::Aes256GcmSiv>);
}

/// RFC 8439, 2.8.2 (skrzynka chacha20poly1305 0.11.0, tests/lib.rs)
const CHACHA: Wektor =
    ("808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f", "070000004041424344454647", "4c616469657320616e642047656e746c656d656e206f662074686520636c617373206f66202739393a204966204920636f756c64206f6666657220796f75206f6e6c79206f6e652074697020666f7220746865206675747572652c2073756e73637265656e20776f756c642062652069742e", "50515253c0c1c2c3c4c5c6c7", "d31a8d34648e60db7b86afbc53ef7ec2a4aded51296e08fea9e2b5a736ee62d63dbea45e8ca9671282fafb69da92728b1a71de0a9e060b2905d6a5b67ecd3b3692ddbd7f2d778b8c9803aee328091b58fab324e4fad675945585808b4831d7bc3ff4def08e4b7a9de576d26586cec64b61161ae10b594f09e26a7e902ecbd0600691");
/// draft-irtf-cfrg-xchacha, dodatek A.1 (ta sama skrzynka)
const XCHACHA: Wektor =
    ("808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f", "404142434445464748494a4b4c4d4e4f5051525354555657", "4c616469657320616e642047656e746c656d656e206f662074686520636c617373206f66202739393a204966204920636f756c64206f6666657220796f75206f6e6c79206f6e652074697020666f7220746865206675747572652c2073756e73637265656e20776f756c642062652069742e", "50515253c0c1c2c3c4c5c6c7", "bd6d179d3e83d43b9576579493c0e939572a1700252bfaccbed2902c21396cbb731c7f1b0b4aa6440bf3a82f4eda7e39ae64c6708c54c216cb96b72e1213b4522f8c9ba40db5d945b11b69b982c1bb9e3f3fac2bc369488f76b2383565d3fff921f9664c97637da9768812f615c68b13b52ec0875924c1c7987947deafd8780acf49");

#[test]
fn chacha_rfc8439_i_xchacha_draft() {
    aead::<chacha20poly1305::ChaCha20Poly1305>(&CHACHA);
    aead::<chacha20poly1305::XChaCha20Poly1305>(&XCHACHA);
}

/// Ascon-AEAD128 (NIST SP 800-232), zestaw KAT z 1089 pozycji, tu nr 1, 2, 34, 514, 1089
/// (skrzynka ascon-aead 0.6.1, tests/data/ascon128.txt)
const ASCON: &[Wektor] = &[
    ("000102030405060708090a0b0c0d0e0f", "000102030405060708090a0b0c0d0e0f", "", "", "4427d64b8e1e1451fc445960f0839bb0"),
    ("000102030405060708090a0b0c0d0e0f", "000102030405060708090a0b0c0d0e0f", "", "00", "103ab79d913a0321287715a979bb8585"),
    ("000102030405060708090a0b0c0d0e0f", "000102030405060708090a0b0c0d0e0f", "00", "", "e79f58f1f541fc51b5d438f8e1dd03f147"),
    ("000102030405060708090a0b0c0d0e0f", "000102030405060708090a0b0c0d0e0f", "000102030405060708090a0b0c0d0e", "000102030405060708090a0b0c0d0e0f1011", "501dfe330ec4528e8d3bc467a02391946e05c9402166b0cfb2e25844ea1277"),
    ("000102030405060708090a0b0c0d0e0f", "000102030405060708090a0b0c0d0e0f", "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f", "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f", "4c086d27a3b51a2333cfc7f22172a9bcad88b8d4d77e50622d788345fa7bee4468915d3f9422289f2349d6a3b4160397"),
];

#[test]
fn ascon_kat() {
    ASCON.iter().for_each(aead::<ascon_aead::AsconAead128>);
}

/// AEGIS-256 z podpisem 256 bitów, wektory 1-5 z draft-irtf-cfrg-aegis-aead
/// (skrzynka aegis 0.9.23, src/test-vectors/aegis-256-test-vectors.json)
const AEGIS: &[Wektor] = &[
    ("1001000000000000000000000000000000000000000000000000000000000000", "1000020000000000000000000000000000000000000000000000000000000000", "00000000000000000000000000000000", "", "754fc3d8c973246dcc6d741412a4b2361181a1d18091082bf0266f66297d167d2e68b845f61a3b0527d31fc7b7b89f13"),
    ("1001000000000000000000000000000000000000000000000000000000000000", "1000020000000000000000000000000000000000000000000000000000000000", "", "", "6a348c930adbd654896e1666aad67de989ea75ebaa2b82fb588977b1ffec864a"),
    ("1001000000000000000000000000000000000000000000000000000000000000", "1000020000000000000000000000000000000000000000000000000000000000", "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f", "0001020304050607", "f373079ed84b2709faee373584585d60accd191db310ef5d8b11833df9dec711b7d28d0c3c0ebd409fd22b44160503073a547412da0854bfb9723020dab8da1a"),
    ("1001000000000000000000000000000000000000000000000000000000000000", "1000020000000000000000000000000000000000000000000000000000000000", "000102030405060708090a0b0c0d", "0001020304050607", "f373079ed84b2709faee373584588c1cc703c81281bee3f6d9966e14948b4a175b2efbdc31e61a98b4465235c2d9"),
    ("1001000000000000000000000000000000000000000000000000000000000000", "1000020000000000000000000000000000000000000000000000000000000000", "101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f3031323334353637", "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f20212223242526272829", "57754a7d09963e7c787583a2e7b859bb24fa1e04d49fd550b2511a358e3bca252a9b1b8b30cc4a67a3aca270c006094d71c20e6910b5161c0826df233d08919a566ec2c05990f734"),
];
/// Wektory 6-9: mają zostać odrzucone. (klucz, nonce, aad, szyfrogram, podpis)
const AEGIS_ZLE: &[Wektor] = &[
    ("1000020000000000000000000000000000000000000000000000000000000000", "1001000000000000000000000000000000000000000000000000000000000000", "0001020304050607", "f373079ed84b2709faee37358458", "8c1cc703c81281bee3f6d9966e14948b4a175b2efbdc31e61a98b4465235c2d9"),
    ("1001000000000000000000000000000000000000000000000000000000000000", "1000020000000000000000000000000000000000000000000000000000000000", "0001020304050607", "f373079ed84b2709faee37358459", "8c1cc703c81281bee3f6d9966e14948b4a175b2efbdc31e61a98b4465235c2d9"),
    ("1001000000000000000000000000000000000000000000000000000000000000", "1000020000000000000000000000000000000000000000000000000000000000", "0001020304050608", "f373079ed84b2709faee37358458", "8c1cc703c81281bee3f6d9966e14948b4a175b2efbdc31e61a98b4465235c2d9"),
    ("1001000000000000000000000000000000000000000000000000000000000000", "1000020000000000000000000000000000000000000000000000000000000000", "0001020304050607", "f373079ed84b2709faee37358458", "8c1cc703c81281bee3f6d9966e14948b4a175b2efbdc31e61a98b4465235c2da"),
];

#[test]
fn aegis256_draft() {
    let nowy = |k: &str, n: &str| {
        aegis::aegis256::Aegis256::<32>::new(&hex(k).try_into().unwrap(), &hex(n).try_into().unwrap())
    };
    for (k, n, tekst, aad, szyfr) in AEGIS {
        let mut d = hex(tekst);
        let t = nowy(k, n).encrypt_in_place(&mut d, &hex(aad));
        assert_eq!([&d[..], &t[..]].concat(), hex(szyfr));
        nowy(k, n).decrypt_in_place(&mut d, &t, &hex(aad)).unwrap();
        assert_eq!(d, hex(tekst));
    }
    for (k, n, aad, c, t) in AEGIS_ZLE {
        let t: [u8; 32] = hex(t).try_into().unwrap();
        assert!(nowy(k, n).decrypt_in_place(&mut hex(c), &t, &hex(aad)).is_err());
    }
}

/// RFC 7748, 6.1 (skrzynka x25519-dalek 3.0.0, tests/x25519_tests.rs)
#[test]
fn x25519_rfc7748() {
    let kl = |s: &str| -> [u8; 32] { hex(s).try_into().unwrap() };
    let a = x25519_dalek::StaticSecret::from(kl("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a"));
    let b = x25519_dalek::StaticSecret::from(kl("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb"));
    let (pa, pb) = (x25519_dalek::PublicKey::from(&a), x25519_dalek::PublicKey::from(&b));
    assert_eq!(pa.to_bytes(), kl("8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a"));
    assert_eq!(pb.to_bytes(), kl("de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f"));
    let wspolny = kl("4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742");
    assert_eq!(a.diffie_hellman(&pb).to_bytes(), wspolny);
    assert_eq!(b.diffie_hellman(&pa).to_bytes(), wspolny);
}

/// FIPS 197 C.3 (AES-256), RFC 5794 (ARIA-256), RFC 3713 (Camellia-256)
#[test]
fn aes_aria_camellia() {
    let k = hex("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f");
    let p = hex("00112233445566778899aabbccddeeff");
    assert_eq!(blok::<aes::Aes256>(&k, &p), hex("8ea2b7ca516745bfeafc49904b496089"));
    assert_eq!(blok::<aria::Aria256>(&k, &p), hex("f92bd7c79fb72e2f2b8f80c1972d24fc"));
    let k = hex("0123456789abcdeffedcba987654321000112233445566778899aabbccddeeff");
    let p = hex("0123456789abcdeffedcba9876543210");
    assert_eq!(blok::<camellia::Camellia256>(&k, &p), hex("9acc237dff16d76c20ef7c919e3a7509"));
}
