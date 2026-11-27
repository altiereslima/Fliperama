//! Registro de falhas: anota no log o endereço e o módulo (DLL) de exceções
//! graves. Ajuda a diagnosticar núcleos que travam.

#[cfg(windows)]
pub fn install() {
    use windows_sys::Win32::System::Diagnostics::Debug::{AddVectoredExceptionHandler, EXCEPTION_POINTERS};
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNT: AtomicU32 = AtomicU32::new(0);

    unsafe extern "system" fn handler(info: *mut EXCEPTION_POINTERS) -> i32 {
        use windows_sys::Win32::Foundation::HMODULE;
        use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT};
        let rec = &*(*info).ExceptionRecord;
        let code = rec.ExceptionCode as u32;
        // só falhas graves (acesso inválido, instrução ilegal, stack overflow, heap)
        if !matches!(code, 0xC0000005 | 0xC000001D | 0xC00000FD | 0xC0000374 | 0xC0000409) {
            return 0; // EXCEPTION_CONTINUE_SEARCH
        }
        if COUNT.fetch_add(1, Ordering::Relaxed) > 8 {
            return 0;
        }
        let addr = rec.ExceptionAddress as usize;
        let mut module: HMODULE = std::ptr::null_mut();
        let mut name = String::from("?");
        if GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            addr as *const u16,
            &mut module,
        ) != 0
        {
            let mut buf = [0u16; 512];
            let n = GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32);
            name = String::from_utf16_lossy(&buf[..n as usize]);
        }
        let off = addr.wrapping_sub(module as usize);
        let extra = if code == 0xC0000005 && rec.NumberParameters >= 2 {
            format!(" ({} em 0x{:x})", if rec.ExceptionInformation[0] == 0 { "leitura" } else { "escrita" }, rec.ExceptionInformation[1])
        } else {
            String::new()
        };
        log::error!("exceção 0x{code:08x} em {name}+0x{off:x}{extra}");
        log::logger().flush();
        0
    }
    unsafe {
        AddVectoredExceptionHandler(0, Some(handler));
    }
    install_panic_log();
}

/// Erros do próprio Fliperama (panic) vão para o log com o local exato.
fn install_panic_log() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let loc = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let msg = info.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| info.payload().downcast_ref::<String>().cloned()).unwrap_or_default();
        log::error!("erro interno em {loc}: {msg}");
        log::logger().flush();
        default(info);
    }));
}

#[cfg(not(windows))]
pub fn install() {}
