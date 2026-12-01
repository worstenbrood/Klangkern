use super::slot_body::SlotBody;
use serde::Deserialize;

#[derive(Deserialize)]
pub(super) struct RackBody {
    #[serde(default)]
    pub(super) revision: u32,
    pub(super) slots: Vec<SlotBody>,
    pub(super) routes: Vec<u32>,
}
