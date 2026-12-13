//! Winlink secure login: the gateway sends `;PQ: challenge`, the client answers
//! `;PR: response`, so the password itself never crosses the link. The method
//! and its constant salt are those used by paclink-unix and wl2k-go.

const SALT: [u8; 64] = [
    77, 197, 101, 206, 190, 249, 93, 200, 51, 243, 93, 237, 71, 94, 239, 138, 68, 108, 70, 185, 225, 137,
    217, 16, 51, 122, 193, 48, 194, 195, 198, 175, 172, 169, 70, 84, 61, 62, 104, 186, 114, 52, 61, 168, 66,
    129, 192, 208, 187, 249, 232, 193, 41, 113, 41, 45, 240, 16, 29, 228, 208, 228, 61, 20,
];

/// The eight digit answer to a challenge.
pub fn response(challenge: &str, password: &str) -> String {
    let mut input = challenge.as_bytes().to_vec();
    input.extend_from_slice(password.as_bytes());
    input.extend_from_slice(&SALT);
    let hash = crate::md5::md5(&input);
    let value = u32::from_le_bytes([hash[0], hash[1], hash[2], hash[3] & 0x3f]);
    let digits = format!("{value:08}");
    digits[digits.len() - 8..].to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn matches_the_wl2k_go_test_vector() {
        assert_eq!(super::response("23753528", "FOOBAR"), "72768415");
    }
}
