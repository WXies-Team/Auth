use std::net::{IpAddr, Ipv4Addr};

// XDB v3: vector offsets and record pointers are little-endian. Only IPv4
// addresses are reversed; IPv6 ranges are already in network byte order.
fn lookup(db: &'static [u8], address: &[u8]) -> Option<&'static str> {
    let offset = 256 + usize::from(u16::from_be_bytes([address[0], address[1]])) * 8;
    let ptr = |i: usize| Some(u32::from_le_bytes(db.get(i..i + 4)?.try_into().ok()?) as usize);
    let (mut first, end) = (ptr(offset)?, ptr(offset + 4)?);
    if first == 0 || first > end {
        return None;
    }
    let n = address.len();
    let width = 2 * n + 6;
    let mut after = end + width;
    let compare = |slice: &[u8]| {
        if n == 4 {
            address.iter().cmp(slice.iter().rev())
        } else {
            address.cmp(slice)
        }
    };
    while first < after {
        let at = first + (after - first) / width / 2 * width;
        let row = db.get(at..at + width)?;
        if compare(&row[..n]).is_lt() {
            after = at
        } else if compare(&row[n..2 * n]).is_gt() {
            first = at + width
        } else {
            let len = usize::from(u16::from_le_bytes([row[2 * n], row[2 * n + 1]]));
            let start = ptr(at + 2 * n + 2)?;
            return std::str::from_utf8(db.get(start..start + len)?).ok();
        }
    }
    None
}
pub(crate) fn region(ip: &str) -> String {
    let Ok(mut addr) = ip
        .trim()
        .split('%')
        .next()
        .unwrap_or_default()
        .parse::<IpAddr>()
    else {
        return String::new();
    };
    if let IpAddr::V6(v) = addr {
        if let Some(v4) = v.to_ipv4_mapped() {
            addr = v4.into()
        } else if v.to_bits() >> 32 == 0x0064ff9b0000000000000000 {
            addr = Ipv4Addr::from_bits(v.to_bits() as u32).into()
        }
    }
    if addr.is_loopback() || addr.is_unspecified() || addr.is_multicast() {
        return String::new();
    }
    let raw = match addr {
        IpAddr::V4(ip) if !ip.is_private() && !ip.is_link_local() && !ip.is_documentation() => {
            lookup(
                include_bytes!("../internal/geoip/ip2region_v4.xdb"),
                &ip.octets(),
            )
        }
        IpAddr::V6(ip)
            if !ip.is_unique_local()
                && !ip.is_unicast_link_local()
                && ip.to_bits() >> 96 != 0x20010db8 =>
        {
            let mut prefix = ip.octets();
            prefix[8..].fill(0);
            lookup(
                include_bytes!("../internal/geoip/ip2region_v6.xdb"),
                &prefix,
            )
        }
        _ => None,
    };
    let mut parts = vec![];
    for (i, name) in raw
        .unwrap_or_default()
        .split('|')
        .take(3)
        .map(str::trim)
        .enumerate()
    {
        if matches!(name, "" | "0")
            || name.eq_ignore_ascii_case("reserved")
            || i == 0 && matches!(name, "中国" | "China")
            || parts.last() == Some(&name)
        {
            continue;
        }
        parts.push(name)
    }
    parts.join(" ")
}
#[test]
fn offline_ranges() {
    for addr in ["::1", "10.1.2.3", "2001:db8::1", "fe80::1%lo", "invalid"] {
        assert_eq!(region(addr), "")
    }
    let dns = region("8.8.8.8");
    assert!(!dns.is_empty());
    assert_eq!(region("64:ff9b::808:808"), dns);
    assert_eq!(region("::ffff:8.8.8.8"), dns);
    assert!(!region("2001:4860:4860::8888").is_empty());
    assert_eq!(region("2001:4860:4860::8888"), region("2001:4860:4860::1"));
}
