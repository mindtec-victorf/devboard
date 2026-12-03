use devboard::notify;

#[test]
fn app_is_asked_to_show_the_notice_and_open_the_card() {
    assert_eq!(
        notify::app_args("b/site/c/7", "Site", "#7 Login: which domain?"),
        ["--hidden", "--notice", "b/site/c/7", "Site", "#7 Login: which domain?"]
    );
}
