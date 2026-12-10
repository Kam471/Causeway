//! `--cfg larp_title_data` when the real title data is built in
//! (`larp-title`, its `DEP_LARP_TITLE_DATA`): the tests that read it.

fn main() {
    println!("cargo::rerun-if-env-changed=LARP_TITLE_DATA");
    if std::env::var("DEP_LARP_TITLE_DATA").as_deref() == Ok("1") {
        println!("cargo::rustc-cfg=larp_title_data");
    }
}
