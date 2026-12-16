use super::{Command, Contents};

#[cfg(target_arch = "wasm32")]
pub(super) fn dispatch(ctx: &egui::Context, commands: Vec<Command>, limit: Option<usize>) {
    use wasm_bindgen_futures::spawn_local;

    let ctx = ctx.clone();
    spawn_local(async move {
        let result = run(commands, limit).await;
        ctx.data_mut(|data| data.insert_temp(super::reply_id(), Some(result)));
        ctx.request_repaint();
    });
}

#[cfg(target_arch = "wasm32")]
async fn run(commands: Vec<Command>, limit: Option<usize>) -> Result<Option<Contents>, String> {
    use js_sys::{Function, Promise, Reflect};
    use wasm_bindgen::{JsCast, JsValue};
    use wasm_bindgen_futures::JsFuture;

    fn error(value: JsValue) -> String {
        value
            .as_string()
            .or_else(|| Reflect::get(&value, &"message".into()).ok()?.as_string())
            .unwrap_or_else(|| "The Backpack operation failed.".to_owned())
    }

    let window = web_sys::window().ok_or("Browser window unavailable.")?;
    let host = Reflect::get(&window, &"rustwarpHost".into()).map_err(error)?;
    let backpack = Reflect::get(&host, &"backpack".into()).map_err(error)?;
    let invoke = Reflect::get(&backpack, &"invoke".into())
        .and_then(JsCast::dyn_into::<Function>)
        .map_err(error)?;
    let call = |method: &str, args: serde_json::Value| {
        invoke
            .call2(&backpack, &method.into(), &args.to_string().into())
            .and_then(JsCast::dyn_into::<Promise>)
            .map(JsFuture::from)
            .map_err(error)
    };
    let mut previous_error = None;
    for command in commands {
        let result = match call(command.method, command.args) {
            Ok(future) => future.await.map_err(error),
            Err(message) => Err(message),
        };
        if let Err(message) = result {
            previous_error = Some(message);
        }
    }
    if let Some(message) = previous_error {
        return Err(message);
    }
    let Some(limit) = limit else {
        return Ok(None);
    };
    let json = call("list", serde_json::json!({ "limit": limit }))?
        .await
        .map_err(error)?
        .as_string()
        .ok_or("The Backpack returned invalid data.")?;
    serde_json::from_str(&json)
        .map(Some)
        .map_err(|err| err.to_string())
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn dispatch(ctx: &egui::Context, commands: Vec<Command>, limit: Option<usize>) {
    let result = if commands.is_empty() {
        Ok(limit.map(|_| Contents::default()))
    } else {
        Err("The Backpack requires the browser runtime.".to_owned())
    };
    ctx.data_mut(|data| data.insert_temp(super::reply_id(), Some(result)));
    ctx.request_repaint();
}
