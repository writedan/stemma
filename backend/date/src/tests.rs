use crate::*;

#[test]
fn test_encoding() {
	let original = "+2024";
	let d = decode_date(original).unwrap();
	assert_eq!(original, d.encode().unwrap());
}