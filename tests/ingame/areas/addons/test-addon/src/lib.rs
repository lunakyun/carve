//! The hostile addon of `tests/ingame/areas/addons.js`: it does the things
//! that could hang or break Carve.

use carve_addon::pumpkin_plugin_api::common::GameMode;
use carve_addon::pumpkin_plugin_api::server::CommandSender;
use carve_addon::{Addon, Type, Value, fire};

fn addon() -> Addon {
    Addon::new("test-addon", "0.1.0")
        // Both fire events Carve listens to while the script waits.
        .effect("addon move %player%", |args, ctx| async move {
            let player = ctx.online(args.player_name(0)?).ok_or("no player")?;
            let world = player.get_world();
            player.teleport((4.0, 100.0, 4.0), None, None, world).await;
            Ok(())
        })
        .effect("addon console %text%", |args, ctx| async move {
            let command = args.text(0)?.to_string();
            ctx.server.execute_command(command, CommandSender::Console).await;
            Ok(())
        })
        // The event's script calls back into this addon while `ping` waits.
        .effect("addon ping %number%", |args, _| async move {
            let n = args.number(0)?;
            fire("ping", &[("n", Value::Number(n))]).await?;
            Ok(())
        })
        // Starts itself again from its own event, without end.
        .effect("addon recurse", |_, _| async {
            fire("again", &[]).await?;
            Ok(())
        })
        .effect("addon fail", |_, _| async { Err("told to fail".to_string()) })
        .effect("addon crash", |_, _| async { std::process::abort() })
        .effect("cast %text% (on|at) %player%", |_, _| async {
            Err("the second addon must not win".to_string())
        })
        .expression("addon doubled %number%", Type::Number, |args, _| {
            Ok(args.number(0)? * 2.0)
        })
        .expression("addon list", Type::List, |_, _| {
            Ok(Value::List(vec!["a".into(), "b".into(), "c".into()]))
        })
        .expression("addon broken value", Type::Text, |_, _| {
            Err::<Value, _>("no value today".to_string())
        })
        // A handler Carve waits for may not fire events itself: `later` does.
        .expression("addon later %player%", Type::Text, |args, ctx| {
            let player = ctx.online(args.player_name(0)?).ok_or("no player")?;
            carve_addon::later(async move {
                player.set_gamemode(GameMode::Creative).await;
            });
            Ok("queued")
        })
        .condition("addon is %text%", |args, _| Ok(args.text(0)? == "on"))
        .event("ping", "addon ping")
        .event("again", "addon again")
}

carve_addon::plugin!(addon);
