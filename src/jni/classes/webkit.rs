use super::{Call, Registry};
use crate::jni::heap::Value;

fn webview_init(_call: &Call) -> Value {
    crate::log!("webkit: WebView constructor called");
    if let Err(e) = crate::webkit::init() {
        crate::log!("webkit: failed to init: {e:#}");
    }
    Value::Void
}

fn load_url(call: &Call) -> Value {
    let url = call.string_arg(0);
    crate::log!("webkit: loadUrl called with {}", url);
    if let Err(e) = crate::webkit::load_url(&url) {
        crate::log!("webkit: failed to load url: {e:#}");
    }
    Value::Void
}

fn load_data(call: &Call) -> Value {
    let data = call.string_arg(0);
    let mime_type = call.string_arg(1);
    crate::log!("webkit: loadData called with {} bytes, mime type: {}", data.len(), mime_type);
    if let Err(e) = crate::webkit::load_url(&data) {
        crate::log!("webkit: failed to load data: {e:#}");
    }
    Value::Void
}

fn evaluate_javascript(call: &Call) -> Value {
    let script = call.string_arg(0);
    crate::log!("webkit: evaluateJavascript called");
    match crate::webkit::evaluate_javascript(&script) {
        Ok(result) => Value::Object(crate::jni::string(&result)),
        Err(e) => {
            crate::log!("webkit: failed to evaluate javascript: {e:#}");
            Value::Object(crate::jni::string(""))
        }
    }
}

fn set_web_view_client(_call: &Call) -> Value {
    if let Err(e) = crate::webkit::set_web_view_client() {
        crate::log!("webkit: failed to set web view client: {e:#}");
    }
    Value::Void
}

fn set_web_chrome_client(_call: &Call) -> Value {
    if let Err(e) = crate::webkit::set_web_chrome_client() {
        crate::log!("webkit: failed to set web chrome client: {e:#}");
    }
    Value::Void
}

fn add_javascript_interface(call: &Call) -> Value {
    let interface_name = call.string_arg(0);
    crate::log!("webkit: addJavascriptInterface called with {}", interface_name);
    if let Err(e) = crate::webkit::add_javascript_interface(&interface_name) {
        crate::log!("webkit: failed to add javascript interface: {e:#}");
    }
    Value::Void
}

fn get_settings(_call: &Call) -> Value {
    crate::log!("webkit: getSettings called");
    Value::Object(crate::jni::record("android/webkit/WebSettings", &[]))
}

fn set_dom_storage_enabled(call: &Call) -> Value {
    let enabled = call.arg(0).as_bool();
    crate::log!("webkit: setDomStorageEnabled({})", enabled);
    if let Err(e) = crate::webkit::set_dom_storage_enabled(enabled) {
        crate::log!("webkit: failed to set dom storage: {e:#}");
    }
    Value::Void
}

fn set_database_enabled(call: &Call) -> Value {
    let enabled = call.arg(0).as_bool();
    crate::log!("webkit: setDatabaseEnabled({})", enabled);
    if let Err(e) = crate::webkit::set_database_enabled(enabled) {
        crate::log!("webkit: failed to set database: {e:#}");
    }
    Value::Void
}

fn set_geolocation_enabled(call: &Call) -> Value {
    let enabled = call.arg(0).as_bool();
    crate::log!("webkit: setGeolocationEnabled({})", enabled);
    if let Err(e) = crate::webkit::set_geolocation_enabled(enabled) {
        crate::log!("webkit: failed to set geolocation: {e:#}");
    }
    Value::Void
}

fn set_mixed_content_mode(call: &Call) -> Value {
    let mode = call.arg(0).as_i64() as i32;
    crate::log!("webkit: setMixedContentMode({})", mode);
    if let Err(e) = crate::webkit::set_mixed_content_mode(mode) {
        crate::log!("webkit: failed to set mixed content mode: {e:#}");
    }
    Value::Void
}

fn set_cache_mode(call: &Call) -> Value {
    let mode = call.arg(0).as_i64() as i32;
    crate::log!("webkit: setCacheMode({})", mode);
    if let Err(e) = crate::webkit::set_cache_mode(mode) {
        crate::log!("webkit: failed to set cache mode: {e:#}");
    }
    Value::Void
}

fn set_user_agent_string(call: &Call) -> Value {
    let agent = call.string_arg(0);
    crate::log!("webkit: setUserAgentString({})", agent);
    Value::Void
}

fn set_javascript_enabled(call: &Call) -> Value {
    let enabled = call.arg(0).as_bool();
    crate::log!("webkit: setJavaScriptEnabled({})", enabled);
    Value::Void
}

pub fn register(registry: &mut Registry) {
    registry.insert("android/webkit/WebView.<init>", webview_init);
    registry.insert("android/webkit/WebView.loadUrl", load_url);
    registry.insert("android/webkit/WebView.loadData", load_data);
    registry.insert("android/webkit/WebView.evaluateJavascript", evaluate_javascript);
    registry.insert("android/webkit/WebView.setWebViewClient", set_web_view_client);
    registry.insert("android/webkit/WebView.setWebChromeClient", set_web_chrome_client);
    registry.insert("android/webkit/WebView.addJavascriptInterface", add_javascript_interface);
    registry.insert("android/webkit/WebView.getSettings", get_settings);
    registry.insert("android/webkit/WebSettings.setDomStorageEnabled", set_dom_storage_enabled);
    registry.insert("android/webkit/WebSettings.setDatabaseEnabled", set_database_enabled);
    registry.insert("android/webkit/WebSettings.setGeolocationEnabled", set_geolocation_enabled);
    registry.insert("android/webkit/WebSettings.setMixedContentMode", set_mixed_content_mode);
    registry.insert("android/webkit/WebSettings.setCacheMode", set_cache_mode);
    registry.insert("android/webkit/WebSettings.setUserAgentString", set_user_agent_string);
    registry.insert("android/webkit/WebSettings.setJavaScriptEnabled", set_javascript_enabled);
}
