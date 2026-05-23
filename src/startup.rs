#[cfg(target_os = "windows")]
pub fn apply_auto_start(enabled: bool) -> Result<(), String> {
    use std::slice;

    use windows::{
        Win32::{
            Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
            System::Registry::{
                HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
                RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegSetValueExW,
            },
        },
        core::PCWSTR,
    };

    const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const VALUE_NAME: &str = "RustCopy";

    let mut key = HKEY::default();
    let run_key = wide_null(RUN_KEY);
    let create_error = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(run_key.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        )
    };

    if create_error != ERROR_SUCCESS {
        return Err(format!("打开自启动注册表失败：{}", create_error.0));
    }

    let value_name = wide_null(VALUE_NAME);
    let result = if enabled {
        let exe =
            std::env::current_exe().map_err(|error| format!("读取当前 exe 路径失败：{error}"))?;
        let command = format!("\"{}\"", exe.display());
        let command = wide_null(&command);
        let bytes = unsafe {
            slice::from_raw_parts(
                command.as_ptr().cast::<u8>(),
                command.len() * std::mem::size_of::<u16>(),
            )
        };

        let set_error =
            unsafe { RegSetValueExW(key, PCWSTR(value_name.as_ptr()), None, REG_SZ, Some(bytes)) };
        if set_error == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("写入自启动注册表失败：{}", set_error.0))
        }
    } else {
        let delete_error = unsafe { RegDeleteValueW(key, PCWSTR(value_name.as_ptr())) };
        if delete_error == ERROR_SUCCESS || delete_error == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(format!("删除自启动注册表失败：{}", delete_error.0))
        }
    };

    unsafe {
        let _ = RegCloseKey(key);
    }

    result
}

#[cfg(not(target_os = "windows"))]
pub fn apply_auto_start(enabled: bool) -> Result<(), String> {
    if enabled {
        Err("当前平台暂未实现开机自动运行设置".to_owned())
    } else {
        Ok(())
    }
}

#[cfg(target_os = "windows")]
fn wide_null(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}
