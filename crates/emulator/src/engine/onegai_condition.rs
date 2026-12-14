use crate::Fault;

use super::AppContext;

pub fn onegai_condition(ctx: &AppContext) -> Result<i32, Fault> {
    ctx.i32_at(AppContext::ONEGAI_CONDITION)
}
