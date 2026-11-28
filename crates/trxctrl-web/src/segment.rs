//! Is a browser in the same network segment as this computer? (Same IP
//! subnet as one of the network interfaces, e.g. the Wi-Fi of a Pi.)

use std::net::IpAddr;

/// `peer` lies in the subnet of one of the local interfaces.
pub fn same_segment(peer: IpAddr) -> bool {
    let peer = peer.to_canonical();
    interfaces().iter().any(|(addr, mask)| in_subnet(peer, *addr, *mask))
}

fn in_subnet(peer: IpAddr, addr: IpAddr, mask: IpAddr) -> bool {
    match (peer, addr, mask) {
        (IpAddr::V4(p), IpAddr::V4(a), IpAddr::V4(m)) => {
            let m = u32::from(m);
            m != 0 && u32::from(p) & m == u32::from(a) & m
        }
        (IpAddr::V6(p), IpAddr::V6(a), IpAddr::V6(m)) => {
            let m = u128::from(m);
            m != 0 && u128::from(p) & m == u128::from(a) & m
        }
        _ => false,
    }
}

/// Addresses and netmasks of the interfaces that are up (loopback excluded).
#[cfg(unix)]
fn interfaces() -> Vec<(IpAddr, IpAddr)> {
    use std::net::{Ipv4Addr, Ipv6Addr};

    // SAFETY: getifaddrs/freeifaddrs as documented; the list is only read
    // while it is alive, and sockaddr pointers are cast according to sa_family.
    unsafe {
        let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut list) != 0 {
            return Vec::new();
        }
        let ip = |sa: *const libc::sockaddr| -> Option<IpAddr> {
            if sa.is_null() {
                return None;
            }
            match (*sa).sa_family as i32 {
                libc::AF_INET => {
                    let sin = &*(sa as *const libc::sockaddr_in);
                    Some(IpAddr::V4(Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr))))
                }
                libc::AF_INET6 => {
                    let sin6 = &*(sa as *const libc::sockaddr_in6);
                    Some(IpAddr::V6(Ipv6Addr::from(sin6.sin6_addr.s6_addr)))
                }
                _ => None,
            }
        };
        let mut out = Vec::new();
        let mut cur = list;
        while !cur.is_null() {
            let ifa = &*cur;
            let up = ifa.ifa_flags & libc::IFF_UP as libc::c_uint != 0;
            let loopback = ifa.ifa_flags & libc::IFF_LOOPBACK as libc::c_uint != 0;
            if up && !loopback {
                if let (Some(a), Some(m)) = (ip(ifa.ifa_addr), ip(ifa.ifa_netmask)) {
                    out.push((a, m));
                }
            }
            cur = ifa.ifa_next;
        }
        libc::freeifaddrs(list);
        out
    }
}

#[cfg(not(unix))]
fn interfaces() -> Vec<(IpAddr, IpAddr)> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subnet() {
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        let (a, m) = (ip("192.168.4.1"), ip("255.255.255.0"));
        assert!(in_subnet(ip("192.168.4.23"), a, m));
        assert!(!in_subnet(ip("192.168.5.23"), a, m));
        assert!(!in_subnet(ip("192.168.4.23"), a, ip("0.0.0.0")));
        let (a6, m6) = (ip("fe80::1"), ip("ffff:ffff:ffff:ffff::"));
        assert!(in_subnet(ip("fe80::abcd"), a6, m6));
        assert!(!in_subnet(ip("2001:db8::1"), a6, m6));
        assert!(!in_subnet(ip("192.168.4.23"), a6, m6));
    }

    #[test]
    fn own_address_is_in_segment() {
        // Every non-loopback interface address is in its own subnet.
        for (a, _) in interfaces() {
            assert!(same_segment(a), "{a}");
        }
    }
}
