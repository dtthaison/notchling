use super::*;

#[gpui::test]
fn draft_account_button_names_chosen_account_and_menu_changes_it_until_sent(
    cx: &mut TestAppContext,
) {
    let (chat, mut window, calls) = open(cx, snapshot(true, 2), |_, _| Ok(json!({})));
    let draft_id = window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.open_draft_with_account(
                CODEX,
                "work/app",
                None,
                Some("acct-2222222222222222".into()),
                cx,
            );
            view.selected.clone().unwrap()
        })
    });
    settle(&mut window);

    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let s = view.selected_session().unwrap().clone();
            let adapter = tool::adapter(&s);
            assert_eq!(adapter.account(view, &s).unwrap().text, "spare@example.com");

            let menu = adapter.account_menu(view, &s).expect("draft menu");
            assert_eq!(menu.targets.len(), 3);
            assert_eq!(
                menu.targets[0].place,
                Place::Active,
                "first row follows active"
            );

            adapter.account_move(view, draft_id.clone(), menu.targets[0].clone(), cx);
            let s = view.selected_session().unwrap().clone();
            assert_eq!(
                tool::adapter(&s).account(view, &s).unwrap().text,
                "main@example.com"
            );
            assert_eq!(
                tool::adapter(&s).send(view, &s, "hi").args.get("account"),
                None
            );

            adapter.account_move(view, draft_id.clone(), menu.targets[2].clone(), cx);
            let s = view.selected_session().unwrap().clone();
            assert_eq!(
                tool::adapter(&s).account(view, &s).unwrap().text,
                "spare@example.com"
            );
            assert_eq!(
                tool::adapter(&s).send(view, &s, "hi").args["account"],
                json!("acct-2222222222222222")
            );

            view.first_message_sent(&draft_id, "hi");
            let s = view.selected_session().unwrap().clone();
            assert!(
                tool::adapter(&s).account_menu(view, &s).is_none(),
                "draft menu locks once the first message is sent"
            );
            adapter.account_move(view, draft_id.clone(), menu.targets[0].clone(), cx);
            assert_eq!(
                tool::adapter(&s).account(view, &s).unwrap().text,
                "spare@example.com"
            );

            view.first_message_failed(&draft_id, "hi");
            let s = view.selected_session().unwrap().clone();
            assert!(
                tool::adapter(&s).account_menu(view, &s).is_some(),
                "failed first message unlocks draft menu"
            );
            assert_eq!(
                tool::adapter(&s).account(view, &s).unwrap().text,
                "spare@example.com"
            );
        });
    });
    assert!(
        calls.lock().unwrap().is_empty(),
        "changing a draft's account must not call the daemon"
    );
}

#[gpui::test]
fn the_button_of_a_starting_draft_opens_the_accounts(cx: &mut TestAppContext) {
    let (chat, mut window, _) = open(cx, snapshot(true, 2), |_, _| Ok(json!({})));
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.open_draft_with_account(CODEX, "work/app", None, None, cx);
            let id = view.selected.clone().unwrap();
            view.first_message_sent(&id, "hi");
            let s = view.selected_session().unwrap().clone();
            let adapter = tool::adapter(&s);
            let tip = adapter.account(view, &s).unwrap().tip;
            assert_eq!(tip, t::chat::codex_draft_starting());
            assert!(view.sheet.is_none());
            adapter.account_click(view, cx);
            assert!(!view.account_menu);
            assert!(view.sheet.is_some());
        });
    });
}
