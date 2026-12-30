//! The routes that someone has added, besides those that come from the addresses and the routers.
//! They are looked at together: the most specific one wins and, if tied, the one of the card.

use super::Result;
use super::packet::Link;
use alloc::vec::Vec;
use comun::nt::{Endpoint, ROUTES, StaticRoute, Status};
use core::cmp::Reverse;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[derive(Clone, Copy, PartialEq)]
pub struct Route {
    to: IpAddr,
    /// How many bits have to be equal.
    length: u8,
    /// Which machine it goes through. `None` if they are on this same network.
    through: Option<IpAddr>,
    metric: u32,
}

/// The bits aligned to the left, whatever version they are of.
fn bits(address: IpAddr) -> u128 {
    match address {
        IpAddr::V4(address) => (address.to_bits() as u128) << 96,
        IpAddr::V6(address) => address.to_bits(),
    }
}

fn mask(length: u8) -> u128 {
    u128::MAX.checked_shl(128 - length as u32).unwrap_or(0)
}

fn address(family: u16, octets: [u8; 16]) -> Option<IpAddr> {
    let [a, b, c, d, ..] = octets;
    match family {
        Endpoint::V4 => Some(Ipv4Addr::new(a, b, c, d).into()),
        Endpoint::V6 => Some(Ipv6Addr::from(octets).into()),
        _ => None,
    }
}

fn octets(address: IpAddr) -> [u8; 16] {
    let mut octets = [0; 16];
    match address {
        IpAddr::V4(address) => octets[..4].copy_from_slice(&address.octets()),
        IpAddr::V6(address) => octets = address.octets(),
    }
    octets
}

impl Route {
    /// If it makes sense.
    fn read(route: &StaticRoute) -> Result<Self> {
        let bad = Status::INVALID_PARAMETER;
        let to = address(route.family, route.to).ok_or(bad)?;
        let through = address(route.family, route.through).ok_or(bad)?;
        let longest = if to.is_ipv4() { 32 } else { 128 };
        let length = u8::try_from(route.length).map_err(|_| bad)?;
        let is_whole = length <= longest && bits(to) & !mask(length) == 0;
        let is_broadcast = matches!(through, IpAddr::V4(one) if one.is_broadcast());
        let is_odd = |one: IpAddr| one.is_loopback() || one.is_multicast();
        if !is_whole || is_odd(to) || is_odd(through) || is_broadcast {
            return Err(bad);
        }
        Ok(Self {
            to,
            length,
            through: (!through.is_unspecified()).then_some(through),
            metric: route.metric,
        })
    }

    fn give(&self) -> StaticRoute {
        StaticRoute {
            to: octets(self.to),
            through: self.through.map_or([0; 16], octets),
            family: match self.to {
                IpAddr::V4(_) => Endpoint::V4,
                IpAddr::V6(_) => Endpoint::V6,
            },
            length: self.length as u16,
            metric: self.metric,
        }
    }

    fn matches(&self, to: IpAddr) -> bool {
        self.to.is_ipv4() == to.is_ipv4() && (bits(self.to) ^ bits(to)) & mask(self.length) == 0
    }

    fn is_same(&self, other: &Self) -> bool {
        (self.to, self.length, self.through) == (other.to, other.length, other.through)
    }
}

impl Link {
    /// It goes straight to that machine, without another one in between.
    fn is_beside(&self, to: IpAddr) -> bool {
        let is_direct = |route: &Route| route.through.is_none() && route.matches(to);
        self.beside(to).is_some() || self.routes.iter().any(is_direct)
    }

    /// With the address it has now, there is no way to reach some routers.
    fn is_active(&self, route: &Route) -> bool {
        route.through.is_none_or(|through| self.is_beside(through))
    }

    /// Who is given what goes to that machine, if some added route decides it. `normal` is how
    /// many bits are equal in the one it would use otherwise.
    pub fn added_hop(&self, to: IpAddr, normal: Option<u8>) -> Option<IpAddr> {
        let fitting = self.routes.iter().filter(|route| route.matches(to));
        let best = fitting
            .filter(|route| self.is_active(route))
            .min_by_key(|route| (Reverse(route.length), route.metric))?;
        let is_better = normal.is_none_or(|normal| best.length > normal);
        is_better.then(|| best.through.unwrap_or(to))
    }

    /// Those that are in use.
    pub fn known_routes(&self) -> [StaticRoute; ROUTES] {
        let mut all = [StaticRoute::default(); ROUTES];
        let active = self.routes.iter().filter(|route| self.is_active(route));
        for (place, route) in all.iter_mut().zip(active) {
            *place = route.give();
        }
        all
    }

    /// With `is_kept` it comes from before: the network may not be ready yet to know whether that
    /// router is on it.
    pub fn add_route(&mut self, route: &StaticRoute, is_kept: bool) -> Result {
        let mut route = Route::read(route)?;
        // As in Windows, one's own address means that they are on this network.
        if route.through.is_some_and(|through| self.is_here(through)) {
            route.through = None;
        }
        if self.routes.iter().any(|other| other.is_same(&route)) {
            return Err(Status::ADDRESS_ALREADY_EXISTS);
        }
        if !is_kept && !self.is_active(&route) {
            return Err(Status::NETWORK_UNREACHABLE);
        }
        if self.routes.len() == ROUTES {
            return Err(Status::QUOTA_EXCEEDED);
        }
        self.routes.push(route);
        Ok(())
    }

    /// Those that go to that network, all of them if it does not say through where. That of the
    /// card to everywhere can also be removed, until it is configured again.
    pub fn remove_route(&mut self, route: &StaticRoute) -> Result {
        let mut wanted = Route::read(route)?;
        if wanted.through.is_some_and(|through| self.is_here(through)) {
            wanted.through = None;
        }
        let is_wanted = |route: &Route| {
            let is_it = wanted.through.is_none() || wanted.through == route.through;
            (route.to, route.length) == (wanted.to, wanted.length) && is_it
        };
        let before = self.routes.len();
        self.routes.retain(|route| !is_wanted(route));
        let mut is_done = self.routes.len() != before;
        if let Some(gateway) = self.gateway(wanted.to.is_ipv4()) {
            let normal = Route {
                length: 0,
                through: Some(gateway),
                ..wanted
            };
            if wanted.length == 0 && is_wanted(&normal) {
                self.forget_gateway(wanted.to.is_ipv4());
                is_done = true;
            }
        }
        match is_done {
            true => Ok(()),
            false => Err(Status::NOT_FOUND),
        }
    }

    /// Another metric for one that there is already.
    pub fn change_route(&mut self, route: &StaticRoute) -> Result {
        let wanted = Route::read(route)?;
        let mut all = self.routes.iter_mut();
        let found = all.find(|route| route.is_same(&wanted));
        found.ok_or(Status::NOT_FOUND)?.metric = wanted.metric;
        Ok(())
    }
}

pub type Routes = Vec<Route>;
