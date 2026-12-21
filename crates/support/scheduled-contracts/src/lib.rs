//! Scheduled v1 wire types.

pub mod gateway;

pub mod v1 {
    include!(concat!(env!("OUT_DIR"), "/scheduled.v1.rs"));
}
