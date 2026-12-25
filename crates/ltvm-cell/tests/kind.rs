use ltvm_cell::{Error, Kind, read};

// Made by the TON tools. `H` stands for a hash, 32 bytes of `11`.
const LIBRARY: &str = "b5ee9c72 01 01 01 01 00 23 00 0842 02H";
const PRUNED: &str = "b5ee9c72 01 01 01 01 00 26 00 2848 0101H0005";
const PROOF: &str = "b5ee9c72 01 01 02 01 00 4c 00 0946 03H0005 01 2848 0101H0005";
const UPDATE: &str = "b5ee9c72 01 01 02 01 00 6f 00 0a8a 04HH00050005 01 01 2848 0101H0005";
const OVER_PRUNED: &str = "b5ee9c72 01 01 02 01 00 2a 00 2102 ab 01 2848 0101H0005";

fn bytes(hex: &str) -> Vec<u8> {
    let hex = hex.replace('H', &"11".repeat(32));
    let digits: Vec<u32> = hex.chars().filter_map(|sign| sign.to_digit(16)).collect();
    digits
        .chunks(2)
        .map(|pair| pair.iter().fold(0, |byte, digit| byte * 16 + digit))
        .map(|byte| u8::try_from(byte).expect("two digits make a byte"))
        .collect()
}

fn root_kind(hex: &str) -> Result<Kind, Error> {
    read(&bytes(hex)).map(|tree| tree.cell(tree.root()).kind())
}

#[test]
fn every_kind_is_told_by_its_first_byte() {
    assert_eq!(root_kind(LIBRARY), Ok(Kind::Library));
    assert_eq!(root_kind(PRUNED), Ok(Kind::PrunedBranch));
    assert_eq!(root_kind(PROOF), Ok(Kind::MerkleProof));
    assert_eq!(root_kind(UPDATE), Ok(Kind::MerkleUpdate));
    assert_eq!(root_kind(OVER_PRUNED), Ok(Kind::Ordinary));
}

#[test]
fn an_exotic_cell_of_a_wrong_shape_is_an_error() {
    for hex in [
        LIBRARY.replace("02H", "00H"),
        LIBRARY.replace("02H", "05H"),
        LIBRARY.replace("23 00 0842 02H", "24 00 0844 02H00"),
        LIBRARY.replace("23 00 0842 02H", "03 00 0801 c0"),
        LIBRARY.replace("23 00 0842 02H", "02 00 0800"),
        LIBRARY.replace("0842 02H", "0841 02H"),
        PRUNED.replace("0101H", "0100H"),
        PRUNED.replace("0101H", "0108H"),
        PRUNED.replace("0101H", "0103H"),
        OVER_PRUNED.replace("2a 00 2102 ab", "4a 00 0942 02H"),
    ] {
        assert_eq!(
            root_kind(&hex),
            Err(Error::WrongExotic { cell: 0 }),
            "{hex}"
        );
    }
}

#[test]
fn a_level_that_does_not_follow_from_the_cells_is_an_error() {
    for hex in [
        LIBRARY.replace("0842", "2842"),
        PRUNED.replace("2848", "0848"),
        PRUNED.replace("2848", "4848"),
        PROOF.replace("0946", "2946"),
        UPDATE.replace("0a8a", "2a8a"),
        OVER_PRUNED.replace("2102", "0102"),
        OVER_PRUNED.replace("2102", "6102"),
        "b5ee9c72 01 01 01 01 00 02 00 2000".into(),
    ] {
        assert_eq!(root_kind(&hex), Err(Error::WrongLevel { cell: 0 }), "{hex}");
    }
}
