//! 联网更新的两个开关：自动检查新版本（v2 加的，默认开）和每天更新模型资料（默认关）。
//! 默认值只在这里写一次：Config::default 和 v1→v2 迁移都用它
pub(super) const UPDATE_CHECK_DEFAULT: bool = true;
pub(super) const CATALOG_AUTO_DEFAULT: bool = false;
