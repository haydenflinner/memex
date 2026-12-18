//! Peer addresses as text: postcard, then unpadded base64url. The same
//! form the spike prints, so a `mesh_peers` row can hold either.

use iroh::EndpointAddr;

pub fn encode(addr: &EndpointAddr) -> String {
    data_encoding::BASE64URL_NOPAD.encode(&postcard::to_allocvec(addr).unwrap_or_default())
}

pub fn decode(s: &str) -> Result<EndpointAddr, String> {
    let bytes = data_encoding::BASE64URL_NOPAD
        .decode(s.trim().as_bytes())
        .map_err(|e| format!("bad ticket base64: {e}"))?;
    postcard::from_bytes(&bytes).map_err(|e| format!("bad ticket address: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tickets_round_trip() {
        let id = iroh::SecretKey::from_bytes(&[7u8; 32]).public();
        let addr = EndpointAddr::new(id);
        assert_eq!(decode(&encode(&addr)).unwrap(), addr);
        assert!(decode("not base64 !").is_err());
        assert!(decode("AAAA").is_err());
    }
}
