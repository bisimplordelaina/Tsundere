//! Kiểm tra video MỚI NHẤT của từng tài khoản Douyin (qua Lightpanda + CDP), tải video mới, đẩy lên Google Drive.

macro_rules! lazy_re {
    ($name:ident, $pat:expr) => {
        fn $name() -> &'static regex::Regex {
            static R: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
            R.get_or_init(|| regex::Regex::new($pat).unwrap())
        }
    };
}

pub mod baka_noi_mang;
pub mod thu_gom_tsundere;
pub mod drive_dau_phai_vi_cau;
pub mod model_chu_ai_them;
pub mod viet_ra_cho_cau_thoi;
pub mod doc_giup_chu_khong_thich;
pub mod lam_het_roi_do_ngoc;
pub mod tai_ho_dung_hieu_lam;
pub mod do_vo_dung_util;
