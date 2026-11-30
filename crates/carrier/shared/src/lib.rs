//! What the two package carriers have in common: a running package and the roster of them, the
//! interface entries the page is told of, a package's tools as a session sees them, and the route
//! under `/ext/<id>/`. The carriers differ in how a call reaches the package (an instance in this
//! process, or a process of its own over the extension wire) and keep that to themselves; this
//! crate names neither, and neither carrier names the other.

pub mod descriptor;
pub mod frames;
pub mod function;
pub mod gate;
mod limits;
pub mod provider;
pub mod registry;
pub mod routes;
pub mod sync;
pub mod tools;
mod turns;
mod ui_stamp;

pub use function::OwnAgent;
pub use gate::{prompt_spaces, PackageGate};
pub use limits::limits;
pub use harnix_pkg::tool_name;
pub use registry::{Listener, Loaded, OnProgress, Roster, DEFAULT_TIMEOUT};
pub use provider::{ControlSource, PackageEvents, PackageTools};
pub use routes::{Audit, Hosted, Inbound, InboundHost, UiFiles, ViaSource, FRAME_CSP};
pub use tools::{EventScope, MAX_NOTE, NAME as TOOLS_NAME};
pub use turns::settled_turn;
pub use ui_stamp::ui_stamp;
