use crate::engine::wire::Status;

pub(super) fn capture_count(status: &Status) -> usize {
    status.capture_ports.len().min(status.channels.len())
}
pub(super) fn playback_count(status: &Status) -> usize {
    status.playback_ports.len().min(status.channels.len())
}
