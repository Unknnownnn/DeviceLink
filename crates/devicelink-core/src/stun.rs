use rand::RngCore;

/// STUN magic cookie per RFC 5389.
pub const STUN_MAGIC_COOKIE: u32 = 0x2112_A442;

/// Public STUN servers used by both Windows and Android agents.
pub const STUN_SERVERS: &[(&str, u16)] = &[
    ("stun.l.google.com", 19302),
    ("stun1.l.google.com", 19302),
    ("stun.chat.twilio.com", 3478),
    ("stun.sipgate.net", 10000),
];

/// Build a 20-byte RFC 5389 STUN Binding Request with a random 12-byte transaction ID.
pub fn build_stun_binding_request() -> ([u8; 12], [u8; 20]) {
    let mut tx_id = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut tx_id);
    let mut pkt = [0u8; 20];
    pkt[0..2].copy_from_slice(&0x0001u16.to_be_bytes()); // Binding Request
    pkt[2..4].copy_from_slice(&0u16.to_be_bytes()); // Message Length
    pkt[4..8].copy_from_slice(&STUN_MAGIC_COOKIE.to_be_bytes());
    pkt[8..20].copy_from_slice(&tx_id);
    (tx_id, pkt)
}

/// Parse an RFC 5389 STUN Binding Response, returning `(tx_id, ip, port)` for IPv4.
pub fn parse_stun_response(data: &[u8]) -> Option<([u8; 12], String, u16)> {
    if data.len() < 20 {
        return None;
    }
    if u32::from_be_bytes([data[4], data[5], data[6], data[7]]) != STUN_MAGIC_COOKIE {
        return None;
    }
    let mut tx_id = [0u8; 12];
    tx_id.copy_from_slice(&data[8..20]);
    let mut pos = 20;
    while pos + 4 <= data.len() {
        let attr_type = u16::from_be_bytes([data[pos], data[pos + 1]]);
        let attr_len = u16::from_be_bytes([data[pos + 2], data[pos + 3]]) as usize;
        pos += 4;
        if pos + attr_len > data.len() {
            break;
        }
        let value = &data[pos..pos + attr_len];
        if attr_type == 0x0001 && value.len() >= 8 && value[1] == 0x01 {
            let port = u16::from_be_bytes([value[2], value[3]]);
            let ip = format!("{}.{}.{}.{}", value[4], value[5], value[6], value[7]);
            return Some((tx_id, ip, port));
        } else if (attr_type == 0x0020 || attr_type == 0x8020)
            && value.len() >= 8
            && value[1] == 0x01
        {
            let port = u16::from_be_bytes([value[2], value[3]]) ^ 0x2112;
            let raw = u32::from_be_bytes([value[4], value[5], value[6], value[7]]) ^ STUN_MAGIC_COOKIE;
            let ip = std::net::Ipv4Addr::from(raw).to_string();
            return Some((tx_id, ip, port));
        }
        pos += (attr_len + 3) & !3;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binding_request_has_magic_cookie() {
        let (tx_id, pkt) = build_stun_binding_request();
        assert_eq!(&pkt[0..2], &[0x00, 0x01]);
        assert_eq!(&pkt[4..8], &STUN_MAGIC_COOKIE.to_be_bytes());
        assert_eq!(&pkt[8..20], &tx_id);
    }

    #[test]
    fn parses_xor_mapped_address() {
        let tx_id = [7u8; 12];
        let mut pkt = Vec::new();
        pkt.extend_from_slice(&0x0101u16.to_be_bytes());
        pkt.extend_from_slice(&12u16.to_be_bytes());
        pkt.extend_from_slice(&STUN_MAGIC_COOKIE.to_be_bytes());
        pkt.extend_from_slice(&tx_id);
        pkt.extend_from_slice(&0x0020u16.to_be_bytes());
        pkt.extend_from_slice(&8u16.to_be_bytes());
        let xport = 47200u16 ^ 0x2112;
        let xip = u32::from(std::net::Ipv4Addr::new(203, 0, 113, 42)) ^ STUN_MAGIC_COOKIE;
        pkt.extend_from_slice(&[0x00, 0x01]);
        pkt.extend_from_slice(&xport.to_be_bytes());
        pkt.extend_from_slice(&xip.to_be_bytes());
        assert_eq!(
            parse_stun_response(&pkt),
            Some((tx_id, "203.0.113.42".to_string(), 47200))
        );
    }
}
