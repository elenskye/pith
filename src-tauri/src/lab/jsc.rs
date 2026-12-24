//! 系统的 JavaScriptCore（和 WKWebView 同一个引擎）的最小封装：裸上下文，没有窗口、网络、文件，只能算。
//! 只在检查器的子进程里用（`check::child`）：执行超时没有公开接口，停不下来的靠父进程结束整个子进程。

use std::ffi::c_void;
use std::ptr::{null, null_mut};

type Ref = *mut c_void;

#[link(name = "JavaScriptCore", kind = "framework")]
unsafe extern "C" {
    fn JSGlobalContextCreate(class: Ref) -> Ref;
    fn JSGlobalContextRelease(ctx: Ref);
    fn JSStringCreateWithCharacters(chars: *const u16, len: usize) -> Ref;
    fn JSStringRelease(string: Ref);
    fn JSStringGetLength(string: Ref) -> usize;
    fn JSStringGetCharactersPtr(string: Ref) -> *const u16;
    fn JSEvaluateScript(ctx: Ref, script: Ref, this: Ref, url: Ref, line: i32, exception: *mut Ref) -> Ref;
    fn JSValueMakeString(ctx: Ref, string: Ref) -> Ref;
    fn JSValueToStringCopy(ctx: Ref, value: Ref, exception: *mut Ref) -> Ref;
    fn JSValueToObject(ctx: Ref, value: Ref, exception: *mut Ref) -> Ref;
    fn JSValueIsObject(ctx: Ref, value: Ref) -> bool;
    fn JSValueProtect(ctx: Ref, value: Ref);
    fn JSValueUnprotect(ctx: Ref, value: Ref);
    fn JSObjectGetProperty(ctx: Ref, object: Ref, name: Ref, exception: *mut Ref) -> Ref;
    fn JSObjectCallAsFunction(ctx: Ref, object: Ref, this: Ref, argc: usize, argv: *const Ref, exception: *mut Ref) -> Ref;
}

/// 模型那段代码的文件名，出错时从调用栈里认
pub(super) const CANVAS: &str = "canvas.js";

/// JS 字符串，用完释放
struct Text(Ref);

impl Text {
    fn new(text: &str) -> Self {
        let units: Vec<u16> = text.encode_utf16().collect();
        // 复制一份，`units` 可以随后释放。
        Text(unsafe { JSStringCreateWithCharacters(units.as_ptr(), units.len()) })
    }

    fn read(&self) -> String {
        // 指针在字符串释放前有效；空串的指针可能是空的。
        let len = unsafe { JSStringGetLength(self.0) };
        if len == 0 {
            return String::new();
        }
        String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(JSStringGetCharactersPtr(self.0), len) })
    }
}

impl Drop for Text {
    fn drop(&mut self) {
        unsafe { JSStringRelease(self.0) }
    }
}

#[derive(Debug)]
pub(super) struct Thrown {
    pub message: String,
    /// 在 canvas.js 的哪一行，取不到是 0
    pub line: u32,
}

/// 上下文里的一个值，登记过不回收，活到上下文释放（一个上下文只有几个）
#[derive(Clone, Copy)]
pub(super) struct Value(Ref);

/// 一个裸的 JS 上下文。
pub(super) struct Context(Ref);

impl Context {
    pub fn new() -> Self {
        Context(unsafe { JSGlobalContextCreate(null_mut()) })
    }

    /// 在全局跑一段脚本，`name` 是出错时的文件名。
    pub fn eval(&self, script: &str, name: &str) -> Result<Value, Thrown> {
        let (script, name) = (Text::new(script), Text::new(name));
        let mut thrown = null_mut();
        // 各参数在调用期间都有效；出错时交回空指针并填 `thrown`。
        let value = unsafe { JSEvaluateScript(self.0, script.0, null_mut(), name.0, 1, &mut thrown) };
        let value = self.settled(value, thrown)?;
        unsafe { JSValueProtect(self.0, value) };
        Ok(Value(value))
    }

    /// 调 `object.method(参数…)`，参数和结果都是字符串。
    pub fn call(&self, object: Value, method: &str, args: &[&str]) -> Result<String, Thrown> {
        let args: Vec<Ref> = args.iter().map(|arg| {
            let value = unsafe { JSValueMakeString(self.0, Text::new(arg).0) };
            // 放在 Vec（堆）里，JSC 的保守扫描扫不到：造好就登记，调完放掉。
            unsafe { JSValueProtect(self.0, value) };
            value
        }).collect();
        let result = self.invoke(object, method, &args);
        for arg in args {
            unsafe { JSValueUnprotect(self.0, arg) };
        }
        result
    }

    /// 调 `object.method(值)`。
    pub fn give(&self, object: Value, method: &str, value: Value) -> Result<String, Thrown> {
        self.invoke(object, method, &[value.0])
    }

    /// 对象上的一项，要是字符串
    pub fn read_text(&self, object: Value, name: &str) -> Result<String, Thrown> {
        let name = Text::new(name);
        let mut thrown = null_mut();
        let value = unsafe { JSObjectGetProperty(self.0, object.0, name.0, &mut thrown) };
        self.text(self.settled(value, thrown)?)
    }

    fn invoke(&self, object: Value, method: &str, args: &[Ref]) -> Result<String, Thrown> {
        let mut thrown = null_mut();
        let name = Text::new(method);
        let function = unsafe { JSObjectGetProperty(self.0, object.0, name.0, &mut thrown) };
        let function = self.object(self.settled(function, thrown)?)?;
        let mut thrown = null_mut();
        let argv = if args.is_empty() { null() } else { args.as_ptr() };
        let value = unsafe { JSObjectCallAsFunction(self.0, function, object.0, args.len(), argv, &mut thrown) };
        self.text(self.settled(value, thrown)?)
    }

    fn object(&self, value: Ref) -> Result<Ref, Thrown> {
        if !unsafe { JSValueIsObject(self.0, value) } {
            return Err(Thrown { message: "运行器缺少这个方法".into(), line: 0 });
        }
        Ok(unsafe { JSValueToObject(self.0, value, null_mut()) })
    }

    fn text(&self, value: Ref) -> Result<String, Thrown> {
        let mut thrown = null_mut();
        let copy = unsafe { JSValueToStringCopy(self.0, value, &mut thrown) };
        if copy.is_null() {
            return Err(Thrown { message: "取不出文字".into(), line: 0 });
        }
        Ok(Text(copy).read())
    }

    /// 错误对象上的一项，读成字；读不出是空的
    fn read(&self, thrown: Ref, name: &str) -> String {
        let mut ignored = null_mut();
        let object = unsafe { JSValueToObject(self.0, thrown, &mut ignored) };
        if object.is_null() || !ignored.is_null() {
            return String::new();
        }
        let name = Text::new(name);
        let value = unsafe { JSObjectGetProperty(self.0, object, name.0, &mut ignored) };
        if value.is_null() || !ignored.is_null() {
            return String::new();
        }
        self.text(value).unwrap_or_default()
    }

    /// 抛了的换成错误。交回的值还在栈上（JSC 扫得到），马上用掉；要留着的自己登记。
    fn settled(&self, value: Ref, thrown: Ref) -> Result<Ref, Thrown> {
        if thrown.is_null() && !value.is_null() {
            return Ok(value);
        }
        if thrown.is_null() {
            return Err(Thrown { message: "没有交回结果".into(), line: 0 });
        }
        let message = self.text(thrown).unwrap_or_else(|_| "抛了一个读不出的错".into());
        let mut line = 0;
        if unsafe { JSValueIsObject(self.0, thrown) } {
            // 先看调用栈里最靠里的一处 canvas.js（错可能是在运行器里抛的）；语法错没有栈，看它自己的位置
            let stack = self.read(thrown, "stack");
            line = stack.split_once(&format!("{CANVAS}:"))
                .and_then(|(_, rest)| rest.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok())
                .or_else(|| (self.read(thrown, "sourceURL") == CANVAS).then(|| self.read(thrown, "line").parse().ok())?)
                .unwrap_or(0);
        }
        Err(Thrown { message, line })
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        unsafe { JSGlobalContextRelease(self.0) }
    }
}

/// 推演几千轮，每轮的旧 `state` 要能回收。量的是整个进程的内存，所以另起一个进程只跑这一条
#[cfg(test)]
#[test]
fn old_values_are_collected() {
    const ALONE: &str = "PITH_TEST_ALONE";
    if std::env::var_os(ALONE).is_none() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "lab::jsc::old_values_are_collected"]).env(ALONE, "1").output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&out.stderr));
        return;
    }
    let ctx = Context::new();
    let echo = ctx.eval("({ echo: (text) => text + '.' })", "echo.js").unwrap();
    let big = "x".repeat(100_000);
    let used = || super::check::footprint(std::process::id()).unwrap();
    let before = used();
    for _ in 0..2000 {
        assert_eq!(ctx.call(echo, "echo", &[&big]).unwrap().len(), 100_001);
    }
    let grown = used().saturating_sub(before) / 1024 / 1024;
    assert!(grown < 200, "多占了 {grown} MB");
}
