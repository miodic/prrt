mod udp;

#[cfg(not(feature = "dtls"))]
pub use udp::Sock as UnderlyingSock;

#[cfg(feature = "dtls")]
use dtls::Sock as UnderlyingSock;
