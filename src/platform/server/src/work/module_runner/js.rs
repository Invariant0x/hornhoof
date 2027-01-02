use super::{
    limits::{
        JS_GC_THRESHOLD_BYTES, JS_MAX_STACK_BYTES, JS_MEMORY_LIMIT_BYTES, MAX_OUTPUT_BYTES,
        TIMEOUT_MESSAGE, sanitize_error, serialize_and_validate_input, validate_source,
    },
    web::{WebFetcher, WebSession},
};
use rquickjs::{
    Context, Ctx, Error as JsError, Exception, Function, Object, Promise, Runtime,
    Value as JsValue, context::intrinsic, function::Rest,
};
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

const ACCEPT_TEXT: &str = "text/*, application/json, application/xml, */*;q=0.5";
const ACCEPT_JSON: &str = "application/json, text/plain;q=0.5, */*;q=0.1";
const URL_TYPE_ERROR: &str = "The URL must be a string";
const BODY_TYPE_ERROR: &str = "The body cannot be sent as JSON";
const INVALID_JSON_ERROR: &str = "The response is not valid JSON";

type SafeIntrinsics = (
    intrinsic::Date,
    intrinsic::Eval,
    intrinsic::RegExpCompiler,
    intrinsic::RegExp,
    intrinsic::Json,
    intrinsic::MapSet,
    intrinsic::TypedArrays,
    intrinsic::Proxy,
    intrinsic::Promise,
);

/// Executes a JavaScript function body `async (input, web) => { "use strict"; ... }` inside
/// a restricted QuickJS runtime with no module loader, OS/std bindings, timers, or stdout console.
pub(crate) fn run_script(source: &str, input: &Value, timeout: Duration) -> Result<Value, String> {
    let deadline = Instant::now() + timeout;
    run_script_inner(source, input, deadline, Box::new(WebSession::new(deadline)))
}

#[cfg(test)]
pub(crate) fn run_script_with_web(
    source: &str,
    input: &Value,
    timeout: Duration,
    fetcher: Box<dyn WebFetcher>,
) -> Result<Value, String> {
    let deadline = Instant::now() + timeout;
    run_script_inner(source, input, deadline, fetcher)
}

fn run_script_inner(
    source: &str,
    input: &Value,
    deadline: Instant,
    fetcher: Box<dyn WebFetcher>,
) -> Result<Value, String> {
    validate_source(source)?;
    let input_json = serialize_and_validate_input(input)?;
    let timed_out = Rc::new(Cell::new(false));
    let interrupt_flag = timed_out.clone();

    let runtime = Runtime::new().map_err(|_| "Could not start the JS runtime".to_owned())?;
    runtime.set_memory_limit(JS_MEMORY_LIMIT_BYTES);
    runtime.set_max_stack_size(JS_MAX_STACK_BYTES);
    runtime.set_gc_threshold(JS_GC_THRESHOLD_BYTES);
    runtime.set_interrupt_handler(Some(Box::new(move || {
        if Instant::now() >= deadline {
            interrupt_flag.set(true);
            true
        } else {
            false
        }
    })));

    let context = Context::builder()
        .with::<SafeIntrinsics>()
        .build(&runtime)
        .map_err(|_| "Could not create the JS execution context".to_owned())?;

    let fetcher = Rc::new(RefCell::new(fetcher));
    let result = context
        .with(|ctx| evaluate_in_context(&ctx, source, &input_json, deadline, &timed_out, fetcher));
    if timed_out.get() || Instant::now() >= deadline {
        return Err(TIMEOUT_MESSAGE.into());
    }
    result
}

fn evaluate_in_context(
    ctx: &Ctx<'_>,
    source: &str,
    input_json: &str,
    deadline: Instant,
    timed_out: &Rc<Cell<bool>>,
    fetcher: Rc<RefCell<Box<dyn WebFetcher>>>,
) -> Result<Value, String> {
    let input_val = ctx
        .json_parse(input_json)
        .map_err(|err| format_js_error(ctx, err, deadline, timed_out))?;
    let web_obj = build_web_object(ctx, deadline, timed_out, fetcher)
        .map_err(|err| format_js_error(ctx, err, deadline, timed_out))?;

    let async_fn_ctor: Function<'_> = ctx
        .eval("(async function(){}).constructor")
        .map_err(|err| format_js_error(ctx, err, deadline, timed_out))?;

    let wrapped_body = format!("\"use strict\";\n{source}");
    let user_fn: Function<'_> = async_fn_ctor
        .call(("input", "web", wrapped_body))
        .map_err(|err| format_js_error(ctx, err, deadline, timed_out))?;

    // What the input holds is there under its own name too.
    if let Some(map) = input_val.as_object() {
        for entry in map.props::<String, JsValue>() {
            entry
                .and_then(|(name, value)| ctx.globals().set(name, value))
                .map_err(|err| format_js_error(ctx, err, deadline, timed_out))?;
        }
    }

    let promise: Promise<'_> = user_fn
        .call((input_val, web_obj))
        .map_err(|err| format_js_error(ctx, err, deadline, timed_out))?;

    let raw_result = await_promise(ctx, promise, deadline, timed_out)?;
    stringify_output(ctx, raw_result, deadline, timed_out)
}

fn await_promise<'js>(
    ctx: &Ctx<'js>,
    promise: Promise<'js>,
    deadline: Instant,
    timed_out: &Rc<Cell<bool>>,
) -> Result<JsValue<'js>, String> {
    match promise.finish::<JsValue<'js>>() {
        Ok(value) => Ok(value),
        Err(JsError::WouldBlock) => {
            if timed_out.get() || Instant::now() >= deadline {
                timed_out.set(true);
                Err(TIMEOUT_MESSAGE.into())
            } else {
                Err("The script ended with a pending Promise".into())
            }
        }
        Err(err) => Err(format_js_error(ctx, err, deadline, timed_out)),
    }
}

fn build_web_object<'js>(
    ctx: &Ctx<'js>,
    deadline: Instant,
    timed_out: &Rc<Cell<bool>>,
    fetcher: Rc<RefCell<Box<dyn WebFetcher>>>,
) -> rquickjs::Result<Object<'js>> {
    let web_obj = Object::new(ctx.clone())?;

    let text_fetcher = fetcher.clone();
    let text_flag = timed_out.clone();
    let text_fn = Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>, args: Rest<JsValue<'js>>| -> rquickjs::Result<String> {
            perform_web_call(&ctx, args, ACCEPT_TEXT, deadline, &text_flag, &text_fetcher)
        },
    )?;

    let json_fetcher = fetcher;
    let json_flag = timed_out.clone();
    let json_fn = Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>, args: Rest<JsValue<'js>>| -> rquickjs::Result<JsValue<'js>> {
            let text =
                perform_web_call(&ctx, args, ACCEPT_JSON, deadline, &json_flag, &json_fetcher)?;
            ctx.json_parse(text.into_bytes()).map_err(|err| {
                if matches!(err, JsError::Exception) {
                    let _ = ctx.catch();
                }
                if json_flag.get() || Instant::now() >= deadline {
                    json_flag.set(true);
                    Exception::throw_message(&ctx, TIMEOUT_MESSAGE)
                } else {
                    Exception::throw_message(&ctx, INVALID_JSON_ERROR)
                }
            })
        },
    )?;

    web_obj.set("text", text_fn)?;
    web_obj.set("json", json_fn)?;

    let object_ctor: Object<'_> = ctx.globals().get("Object")?;
    let freeze_fn: Function<'_> = object_ctor.get("freeze")?;
    let _: JsValue<'_> = freeze_fn.call((web_obj.clone(),))?;
    Ok(web_obj)
}

fn perform_web_call<'js>(
    ctx: &Ctx<'js>,
    args: Rest<JsValue<'js>>,
    accept: &str,
    deadline: Instant,
    timed_out: &Rc<Cell<bool>>,
    fetcher: &Rc<RefCell<Box<dyn WebFetcher>>>,
) -> rquickjs::Result<String> {
    if timed_out.get() || Instant::now() >= deadline {
        timed_out.set(true);
        return Err(Exception::throw_message(ctx, TIMEOUT_MESSAGE));
    }
    let url = args
        .0
        .first()
        .and_then(|v| v.as_string())
        .and_then(|s| s.to_string().ok())
        .ok_or_else(|| Exception::throw_message(ctx, URL_TYPE_ERROR))?;

    let body = match args.0.get(1).filter(|v| !v.is_undefined() && !v.is_null()) {
        // A text is sent as it is: a script may have made the JSON itself.
        Some(value) => Some(match value.as_string() {
            Some(text) => text.to_string()?,
            None => ctx
                .json_stringify(value.clone())?
                .ok_or_else(|| Exception::throw_message(ctx, BODY_TYPE_ERROR))?
                .to_string()?,
        }),
        None => None,
    };

    let outcome = fetcher
        .borrow_mut()
        .fetch_text(&url, body.as_deref(), accept)
        .map_err(|msg| {
            if msg == TIMEOUT_MESSAGE || Instant::now() >= deadline {
                timed_out.set(true);
                Exception::throw_message(ctx, TIMEOUT_MESSAGE)
            } else {
                Exception::throw_message(ctx, &msg)
            }
        })?;

    if timed_out.get() || Instant::now() >= deadline {
        timed_out.set(true);
        return Err(Exception::throw_message(ctx, TIMEOUT_MESSAGE));
    }
    Ok(outcome)
}

fn stringify_output<'js>(
    ctx: &Ctx<'js>,
    value: JsValue<'js>,
    deadline: Instant,
    timed_out: &Rc<Cell<bool>>,
) -> Result<Value, String> {
    let encoded = ctx
        .json_stringify(value)
        .map_err(|err| format_js_error(ctx, err, deadline, timed_out))?;

    let Some(js_str) = encoded else {
        return Err("The script result cannot be serialized to JSON".into());
    };
    let text = js_str
        .to_string()
        .map_err(|_| "The script result contains an invalid UTF-8 string".to_owned())?;
    if text.len() > MAX_OUTPUT_BYTES {
        return Err("The script result is larger than allowed (128 KiB)".into());
    }
    serde_json::from_str(&text).map_err(|_| "The script result is not valid JSON".to_owned())
}

fn format_js_error(
    ctx: &Ctx<'_>,
    err: JsError,
    deadline: Instant,
    timed_out: &Rc<Cell<bool>>,
) -> String {
    if timed_out.get() || Instant::now() >= deadline {
        timed_out.set(true);
        return TIMEOUT_MESSAGE.into();
    }
    if !matches!(err, JsError::Exception) {
        return sanitize_error(&format!("The script failed: {err}"));
    }
    let caught = ctx.catch();
    extract_exception_message(&caught)
}

fn extract_exception_message(value: &JsValue<'_>) -> String {
    if let Some(exc) = value.as_exception() {
        let name = exc
            .as_object()
            .get::<_, rquickjs::String<'_>>("name")
            .ok()
            .and_then(|s| s.to_string().ok());
        let message = exc
            .as_object()
            .get::<_, rquickjs::String<'_>>("message")
            .ok()
            .and_then(|s| s.to_string().ok());
        return match (name, message) {
            (Some(n), Some(m)) if !n.is_empty() && !m.is_empty() => {
                sanitize_error(&format!("{n}: {m}"))
            }
            (Some(n), _) if !n.is_empty() => sanitize_error(&n),
            (_, Some(m)) if !m.is_empty() => sanitize_error(&m),
            _ => "The script failed".into(),
        };
    }
    if let Some(s) = value.as_string() {
        if let Ok(text) = s.to_string() {
            return sanitize_error(&text);
        }
    } else if let Some(n) = value.as_number() {
        return sanitize_error(&n.to_string());
    } else if let Some(b) = value.as_bool() {
        return b.to_string();
    }
    "The script failed".into()
}
