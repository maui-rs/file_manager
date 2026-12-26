maui_plugin::native_bridge!(maui_file_manager_invoke, crate::desktop::invoke);

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
impl Bridge {
    pub async fn transfer(
        &self,
        request: serde_json::Value,
        data: &[u8],
    ) -> Result<(serde_json::Value, Vec<u8>), maui_plugin::host::Error> {
        use wasm_bindgen::prelude::*;
        #[wasm_bindgen(module = "/platforms/web/index.js")]
        extern "C" {
            #[wasm_bindgen(catch)]
            async fn transfer(request: &str, data: js_sys::Uint8Array) -> Result<JsValue, JsValue>;
        }
        self.0
            .run_local("transfer", async move {
                let result = transfer(&request.to_string(), js_sys::Uint8Array::from(data))
                    .await
                    .map_err(|e| {
                        maui_plugin::host::Error::native(
                            js_sys::JsString::from(e)
                                .as_string()
                                .unwrap_or_else(|| "Browser file transfer failed".into()),
                        )
                    })?;
                let bytes = result
                    .dyn_into::<js_sys::Uint8Array>()
                    .map_err(|_| maui_plugin::host::Error::native("Missing file buffer"))?;
                Ok((serde_json::Value::Null, bytes.to_vec()))
            })
            .await
    }
}
