//! `lit-py`. An embedded Python (RustPython) session per `python` cell.
//!
//! One interpreter shared by every cell; each cell id gets its own
//! module scope. `cell.text` holds the committed inputs. A restarted
//! worker replays them into a fresh scope, exactly like the Mimas
//! `repl` cell. Deliberately not first-class: no page filesystem, no
//! host fx, just the frozen stdlib and a per-eval stdout/stderr
//! capture so `print` and tracebacks land in the cell log.

use std::cell::RefCell;
use std::collections::HashMap;

use rustpython_vm::{
    builtins::{PyStr, PyTuple},
    scope::Scope,
    AsObject, Interpreter, Settings, VirtualMachine,
};
use wasm_bindgen::prelude::*;

/// Runs once per scope. `_no`/`_ne` are the cell's own capture buffers;
/// `sys.stdout`/`sys.stderr` are process-global, so `_nhook()` re-points
/// them at the start of every eval. A later cell's prelude would
/// otherwise steal an earlier cell's stream.
const PRELUDE: &str = r#"import sys as _nsys
import io as _nio
import json as _njson
import types as _ntypes
import builtins as _nbuiltins
try:
    import os as _nos
except ImportError:
    _nos = _ntypes.ModuleType('os')
    _nos_path = _ntypes.ModuleType('os.path')
    def _npath_join(*parts):
        raw = [str(x) for x in parts if str(x) != '']
        if not raw:
            return ''
        lead = '/' if raw[0].startswith('/') else ''
        parts = [x.strip('/') for x in raw]
        return lead + '/'.join(parts)
    def _npath_dirname(path):
        return str(path).rstrip('/').rsplit('/', 1)[0] if '/' in str(path).rstrip('/') else ''
    def _npath_basename(path):
        return str(path).rstrip('/').rsplit('/', 1)[-1]
    def _npath_split(path):
        return (_npath_dirname(path), _npath_basename(path))
    def _npath_splitext(path):
        base = _npath_basename(path)
        if '.' in base and not base.startswith('.'):
            stem, ext = base.rsplit('.', 1)
            return (_npath_dirname(path) + '/' + stem if _npath_dirname(path) else stem, '.' + ext)
        return (str(path), '')
    def _npath_normpath(path):
        abs_prefix = str(path).startswith('/')
        parts = []
        for part in str(path).split('/'):
            if part in ('', '.'):
                continue
            if part == '..':
                if parts:
                    parts.pop()
            else:
                parts.append(part)
        return ('/' if abs_prefix else '') + '/'.join(parts) or ('/' if abs_prefix else '.')
    def _npath_isabs(path):
        return str(path).startswith('/')
    def _npath_false(path):
        return False
    def _npath_zero(path):
        return 0
    def _npath_abspath(path):
        return _npath_normpath(path if _npath_isabs(path) else '/' + str(path))
    _nos_path.join = _npath_join
    _nos_path.dirname = _npath_dirname
    _nos_path.basename = _npath_basename
    _nos_path.split = _npath_split
    _nos_path.splitext = _npath_splitext
    _nos_path.normpath = _npath_normpath
    _nos_path.isabs = _npath_isabs
    _nos_path.abspath = _npath_abspath
    _nos_path.realpath = _npath_abspath
    def _npath_identity(path):
        return str(path)
    def _npath_expandvars(path):
        return str(path)
    def _npath_commonpath(paths):
        paths = [str(x) for x in paths]
        if not paths:
            raise ValueError('commonpath() arg is an empty sequence')
        split = [x.split('/') for x in paths]
        out = []
        for parts in zip(*split):
            if len(set(parts)) != 1:
                break
            out.append(parts[0])
        return '/'.join(out) or '/'
    def _npath_relpath(path, start='.'):
        return str(path)
    _nos_path.expanduser = _npath_identity
    _nos_path.expandvars = _npath_expandvars
    _nos_path.islink = _npath_false
    _nos_path.lexists = _npath_false
    _nos_path.ismount = _npath_false
    _nos_path.isjunction = _npath_false
    _nos_path.isdevdrive = _npath_false
    def _npath_commonprefix(paths):
        paths = [str(x) for x in paths]
        if not paths:
            return ''
        out = ''
        for chars in zip(*paths):
            if len(set(chars)) != 1:
                break
            out += chars[0]
        return out
    _nos_path.commonpath = _npath_commonpath
    _nos_path.commonprefix = _npath_commonprefix
    _nos_path.relpath = _npath_relpath
    _nos_path.getmtime = _npath_zero
    _nos_path.getatime = _npath_zero
    _nos_path.getctime = _npath_zero
    _nos_path.exists = _npath_false
    _nos_path.isfile = _npath_false
    _nos_path.isdir = _npath_false
    _nos_path.getsize = _npath_zero
    _nos.path = _nos_path
    _nos.name = 'posix'
    _nos.sep = '/'
    _nos.pathsep = ':'
    _nos.curdir = '.'
    _nos.pardir = '..'
    _nos.linesep = '\n'
    _nos.environ = {}
    def _ngetcwd():
        return '/'
    def _nunsupported(*args, **kwargs):
        raise OSError('host os is unavailable inside Nina page python')
    _nos.O_RDONLY = 0
    _nos.O_WRONLY = 1
    _nos.O_RDWR = 2
    _nos.O_APPEND = 8
    _nos.O_CREAT = 64
    _nos.O_TRUNC = 512
    _nos.O_EXCL = 128
    _nos.O_DIRECTORY = 65536
    _nos.O_NOFOLLOW = 131072
    class _nstat_result(tuple):
        pass
    class _nPathLike:
        def __fspath__(self):
            return str(self)
        @classmethod
        def register(cls, sub):
            return sub
    _nos.stat_result = _nstat_result
    _nos.PathLike = _nPathLike
    _nrandstate = [0x9e3779b9]
    def _nurandom(n):
        out = bytearray()
        while len(out) < n:
            x = _nrandstate[0]
            x ^= (x << 13) & 0xffffffff
            x ^= x >> 17
            x ^= (x << 5) & 0xffffffff
            _nrandstate[0] = x & 0xffffffff
            out.extend(x.to_bytes(4, 'little'))
        return bytes(out[:n])
    _nos.urandom = _nurandom
    _nos.open = _nunsupported
    _nos.close = _nunsupported
    _nos.fdopen = _nunsupported
    _nos.stat = _nunsupported
    _nos.lstat = _nunsupported
    _nos.fstat = _nunsupported
    _nos.scandir = _nunsupported
    _nos.utime = _nunsupported
    _nos.chmod = _nunsupported
    _nos.getcwd = _ngetcwd
    _nos.chdir = _nunsupported
    _nos.mkdir = _nunsupported
    _nos.makedirs = _nunsupported
    _nos.remove = _nunsupported
    _nos.unlink = _nunsupported
    _nos.rmdir = _nunsupported
    _nos.removedirs = _nunsupported
    _nos.renames = _nunsupported
    _nos.replace = _nunsupported
    _nos.symlink = _nunsupported
    _nos.link = _nunsupported
    _nos.access = _nunsupported
    _nos.chown = _nunsupported
    _nos.truncate = _nunsupported
    _nos.rename = _nunsupported
    _nos.system = _nunsupported
    def _nlistdir_initial(path='.'):
        return []
    _nos.listdir = _nlistdir_initial
    _nsys.modules['os'] = _nos
    _nsys.modules['os.path'] = _nos_path
    _nposix = _ntypes.ModuleType('posix')
    _nposix.environ = _nos.environ
    _nposix.getcwd = _ngetcwd
    _nposix.sep = '/'
    _nposix.pathsep = ':'
    _nposix.linesep = '\n'
    _nposix.stat = _nunsupported
    _nposix.listdir = _nlistdir_initial
    _nposix.supports_bytes_environ = False
    _nsys.modules['posix'] = _nposix
_no = _nio.StringIO()
_ne = _nio.StringIO()
_NFILES = {}
_NROOT = '/__nina_vfs__/'
def _nhook():
    _nsys.stdout = _no
    _nsys.stderr = _ne
def _nfmt(exc):
    if isinstance(exc, SyntaxError):
        s = '  File \"%s\", line %s\n' % (exc.filename or '?', exc.lineno or 0)
        if exc.text:
            s += '    ' + exc.text.strip() + '\n'
        s += 'SyntaxError: %s\n' % exc.msg
        return s
    lines = ['Traceback (most recent call last):\n']
    tb = exc.__traceback__
    while tb is not None:
        f = tb.tb_frame.f_code
        lines.append('  File \"%s\", line %s, in %s\n' % (f.co_filename, tb.tb_lineno, f.co_name))
        tb = tb.tb_next
    lines.append('%s: %s\n' % (type(exc).__name__, exc))
    return ''.join(lines)
def _ndrain():
    o = _no.getvalue()
    e = _ne.getvalue()
    _no.seek(0); _no.truncate(0)
    _ne.seek(0); _ne.truncate(0)
    return o, e
def _nkey(path):
    if not isinstance(path, str):
        return None
    p = path.replace('\\', '/')
    if p.startswith(_NROOT):
        p = p[len(_NROOT):]
    while p.startswith('./'):
        p = p[2:]
    abs_prefix = p.startswith('/')
    parts = []
    for part in p.split('/'):
        if part in ('', '.'):
            continue
        if part == '..':
            if parts:
                parts.pop()
        else:
            parts.append(part)
    out = '/'.join(parts)
    if abs_prefix and not path.startswith(_NROOT):
        return '/' + out
    return out
def _ninstall_files(payload):
    _NFILES.clear()
    _NFILES.update(_njson.loads(payload))
def _nchildren(key):
    key = _nkey(key) or ''
    prefix = (key.rstrip('/') + '/') if key else ''
    out = set()
    for name in _NFILES:
        if not name.startswith(prefix):
            continue
        rest = name[len(prefix):]
        if rest:
            out.add(rest.split('/')[0])
    return sorted(out)
def _nisdir(path):
    key = _nkey(path)
    if key is None:
        return False
    prefix = key.rstrip('/') + '/'
    return any(name.startswith(prefix) for name in _NFILES)
_nopen = _nbuiltins.open
def open(file, mode='r', buffering=-1, encoding=None, errors=None, newline=None, closefd=True, opener=None):
    key = _nkey(file)
    if key in _NFILES and 'w' not in mode and 'a' not in mode and '+' not in mode and 'x' not in mode:
        data = _NFILES[key]
        if 'b' in mode:
            return _nio.BytesIO(data.encode(encoding or 'utf-8', errors or 'strict'))
        return _nio.StringIO(data, newline=newline)
    return _nopen(file, mode, buffering, encoding, errors, newline, closefd, opener)
_nbuiltins_open = _nbuiltins.open
_nbuiltins.open = open
try:
    _nos_path_exists = _nos.path.exists
    _nos_path_isfile = _nos.path.isfile
    _nos_path_isdir = _nos.path.isdir
    _nos_listdir = _nos.listdir
    def _nexists(path):
        key = _nkey(path)
        return key in _NFILES or _nisdir(key) or _nos_path_exists(path)
    def _nisfile(path):
        key = _nkey(path)
        return key in _NFILES or _nos_path_isfile(path)
    def _nisdirpath(path):
        key = _nkey(path)
        return _nisdir(key) or _nos_path_isdir(path)
    def _nlistdir(path='.'):
        names = _nchildren(path)
        if names:
            return names
        return _nos_listdir(path)
    def _ngetsize(path):
        key = _nkey(path)
        if key in _NFILES:
            return len(_NFILES[key].encode('utf-8'))
        return 0
    def _nwalk(top):
        key = (_nkey(top) or '').rstrip('/')
        prefix = (key + '/') if key else ''
        dirs = sorted(set(x[len(prefix):].split('/')[0] for x in _NFILES if x.startswith(prefix) and '/' in x[len(prefix):]))
        files = sorted(set(x[len(prefix):] for x in _NFILES if x.startswith(prefix) and '/' not in x[len(prefix):]))
        if files or dirs:
            yield key or '.', dirs, files
        for d in dirs:
            sub = (prefix + d).rstrip('/')
            for row in _nwalk(sub):
                yield row
    _nos.path.exists = _nexists
    _nos.path.isfile = _nisfile
    _nos.path.isdir = _nisdirpath
    _nos.path.getsize = _ngetsize
    _nos.listdir = _nlistdir
    _nos.walk = _nwalk
except Exception:
    pass
try:
    import importlib.abc as _nabc
    import importlib.machinery as _nmach
    class _NVLoader(_nabc.Loader):
        def create_module(self, spec):
            return None
        def exec_module(self, module):
            key = module.__spec__.origin
            module.__file__ = _NROOT + key
            if module.__spec__.submodule_search_locations is not None:
                module.__path__ = [_NROOT + key[:-len('/__init__.py')]]
            code = compile(_NFILES[key], module.__file__, 'exec')
            exec(code, module.__dict__)
    class _NVFinder(_nabc.MetaPathFinder):
        def find_spec(self, fullname, path=None, target=None):
            rel = fullname.replace('.', '/')
            filekey = rel + '.py'
            initkey = rel + '/__init__.py'
            if filekey in _NFILES:
                return _nmach.ModuleSpec(fullname, _NVLoader(), origin=filekey)
            if initkey in _NFILES:
                return _nmach.ModuleSpec(fullname, _NVLoader(), origin=initkey, is_package=True)
            return None
    if not any(isinstance(x, _NVFinder) for x in _nsys.meta_path):
        _nsys.meta_path.insert(0, _NVFinder())
    _nvfs_ready = True
except Exception:
    _nvfs_ready = False
def _ninspect(modname):
    import inspect as _ninsp
    try:
        mod = __import__(modname, fromlist=['*'])
    except Exception as exc:
        return _njson.dumps({'module': modname, 'error': '%s: %s' % (type(exc).__name__, exc), 'members': []}, sort_keys=True)
    rows = []
    for name in sorted(dir(mod)):
        if name.startswith('_'):
            continue
        try:
            obj = getattr(mod, name)
        except Exception:
            continue
        if _ninsp.isclass(obj):
            kind = 'class'
        elif _ninsp.isfunction(obj) or _ninsp.isbuiltin(obj):
            kind = 'function'
        elif _ninsp.ismodule(obj):
            kind = 'module'
        else:
            kind = 'value'
        sig = None
        if callable(obj):
            try:
                sig = str(_ninsp.signature(obj))
            except Exception:
                sig = None
        doc = _ninsp.getdoc(obj) or ''
        rows.append({'name': name, 'kind': kind, 'signature': sig, 'doc': doc.split('\n')[0] if doc else ''})
    return _njson.dumps({'module': modname, 'error': None, 'members': rows}, sort_keys=True)
"#;

thread_local! {
    /// Built lazily, a page without a `python` cell never pays the
    /// frozen-stdlib interpreter init. Leaked: `Interpreter`'s drop
    /// (GC finalize) panics outside `enter`, and in the eval worker the
    /// interpreter lives as long as the wasm anyway.
    static INTERP: RefCell<Option<&'static Interpreter>> = const { RefCell::new(None) };
    /// Cell id → module scope (a globals dict is all a session needs).
    static SESSIONS: RefCell<HashMap<String, Scope>> = RefCell::new(HashMap::new());
}

fn with_vm<R>(f: impl FnOnce(&VirtualMachine) -> R) -> R {
    INTERP.with(|i| {
        if i.borrow().is_none() {
            let builder = Interpreter::builder(Settings::default());
            let defs = rustpython_stdlib::stdlib_module_defs(&builder.ctx);
            *i.borrow_mut() = Some(Box::leak(Box::new(
                builder
                    .add_native_modules(&defs)
                    .add_frozen_modules(rustpython_pylib::FROZEN_STDLIB)
                    .build(),
            )));
        }
        i.borrow().as_ref().unwrap().enter(f)
    })
}

/// Create the scope and install the capture prelude. Returns the scope
/// plus true when it was just made (a replay-worthy fresh session).
fn session(vm: &VirtualMachine, id: &str) -> (Scope, bool) {
    SESSIONS.with(|sessions| {
        let mut sessions = sessions.borrow_mut();
        if let Some(scope) = sessions.get(id) {
            return (scope.clone(), false);
        }
        let scope = vm.new_scope_with_builtins();
        if let Err(exc) = vm.run_string(scope.clone(), PRELUDE, "<nina>") {
            eprintln!(
                "prelude error: {:?}",
                exc.as_object()
                    .repr(vm)
                    .map(|x| x.to_string_lossy().into_owned())
            );
            vm.print_exception(&exc);
        }
        sessions.insert(id.to_string(), scope.clone());
        (scope, true)
    })
}

/// Read the drained (stdout, stderr) pair `_ndrain()` returns.
fn drain(vm: &VirtualMachine, scope: &Scope) -> (String, String) {
    let Ok(t) = vm.run_block_expr(scope.clone(), "_ndrain()") else {
        return (String::new(), String::new());
    };
    let get = |i: usize| -> String {
        t.downcast_ref::<PyTuple>()
            .and_then(|tup| tup.as_slice().get(i))
            .and_then(|o| o.downcast_ref::<PyStr>())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    (get(0), get(1))
}

/// Eval one input in the cell's scope: hook streams, run, format any
/// exception with `_nfmt` (→ the captured stderr), drain. `_nfmt` walks
/// `exc.__traceback__` itself, `vm.print_exception` routes through the
/// `traceback` stdlib module, which recurses deep enough to overflow a
/// JS engine's ~1MB stack on wasm.
/// `(out, err)`, `err` is the drained stderr, `None` when empty.
fn eval_in(vm: &VirtualMachine, scope: &Scope, src: &str) -> (String, Option<String>) {
    let _ = vm.run_string(scope.clone(), "_nhook()", "<nina>");
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        vm.run_block_expr(scope.clone(), src)
    }));
    let mut echo: Option<String> = None;
    match result {
        Ok(Ok(v)) => {
            // displayhook: echo the repr of a non-None value, like the
            // interactive interpreter.
            if !vm.is_none(&v) {
                echo = v.repr(vm).ok().map(|r| r.to_string_lossy().into_owned());
            }
        }
        Ok(Err(exc)) => {
            scope
                .globals
                .set_item("_nexc", exc.as_object().to_owned(), vm)
                .ok();
            if vm
                .run_string(
                    scope.clone(),
                    "_ne.write(_nfmt(_nexc))\ndel _nexc",
                    "<nina>",
                )
                .is_err()
            {
                let _ = vm.run_string(
                    scope.clone(),
                    "_ne.write('error formatting traceback\\n')",
                    "<nina>",
                );
            }
        }
        Err(_) => {
            // A panic inside the VM shouldn't cost the whole worker,
            // surface it as the input's error.
            let _ = vm.run_string(
                scope.clone(),
                "_ne.write('rustpython internal error — the cell session may be wedged; re-create it\\n')",
                "<nina>",
            );
        }
    }
    let (o, e) = drain(vm, scope);
    let mut out = o;
    if let Some(repr) = echo {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&repr);
        out.push('\n');
    }
    (out, if e.is_empty() { None } else { Some(e) })
}

fn install_files(vm: &VirtualMachine, scope: &Scope, files: &HashMap<String, String>) {
    let payload = serde_json::to_string(files).unwrap_or_else(|_| "{}".into());
    let literal = serde_json::to_string(&payload).unwrap_or_else(|_| "\"{}\"".into());
    let src = format!("_ninstall_files({literal})");
    let _ = vm.run_string(scope.clone(), &src, "<nina>");
}

/// `pyEval(id, history, input) -> {out, err, replays?, committed}`,
/// the same contract the Mimas `repl` cell's `replEval` returns,
/// without fx. `replays` is present only when the session was rebuilt
/// (first open, or after the worker restarted) and carries each
/// committed input's `{out, err}`.
#[wasm_bindgen(js_name = pyEval)]
pub fn py_eval(id: &str, history_json: &str, input: &str, files_json: &str) -> String {
    let history: Vec<String> = serde_json::from_str(history_json).unwrap_or_default();
    let files: HashMap<String, String> = serde_json::from_str(files_json).unwrap_or_default();
    with_vm(|vm| {
        let (scope, fresh) = session(vm, id);
        install_files(vm, &scope, &files);
        let replays = fresh.then(|| {
            history
                .iter()
                .map(|h| {
                    let (out, err) = eval_in(vm, &scope, h);
                    serde_json::json!({ "out": out, "err": err })
                })
                .collect::<Vec<_>>()
        });
        let (out, err) = if input.is_empty() {
            (String::new(), None)
        } else {
            eval_in(vm, &scope, input)
        };
        serde_json::json!({
            "out": out,
            "err": err,
            "replays": replays,
            "committed": !input.is_empty() && err.is_none(),
        })
        .to_string()
    })
}

#[wasm_bindgen(js_name = pyInspect)]
pub fn py_inspect(id: &str, history_json: &str, files_json: &str, module: &str) -> String {
    let history: Vec<String> = serde_json::from_str(history_json).unwrap_or_default();
    let files: HashMap<String, String> = serde_json::from_str(files_json).unwrap_or_default();
    with_vm(|vm| {
        let (scope, fresh) = session(vm, id);
        install_files(vm, &scope, &files);
        if fresh {
            for h in &history {
                let _ = eval_in(vm, &scope, h);
            }
        }
        let lit = serde_json::to_string(module).unwrap_or_else(|_| "\"\"".into());
        let (out, err) = eval_in(vm, &scope, &format!("print(_ninspect({lit}))"));
        if let Some(err) = err {
            return serde_json::json!({"module": module, "error": err, "members": []}).to_string();
        }
        out.trim().to_string()
    })
}

/// `pyDrop(id)`, free the cell's scope. The dropped `Scope`'s payload
/// is leaked rather than refcounted down, `Py` teardown needs `enter`,
/// and a scope's worth of objects is small and reclaimed with the
/// worker anyway.
#[wasm_bindgen(js_name = pyDrop)]
pub fn py_drop(id: &str) {
    SESSIONS.with(|sessions| {
        if let Some(scope) = sessions.borrow_mut().remove(id) {
            std::mem::forget(scope);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn eval(id: &str, history: &[&str], input: &str) -> serde_json::Value {
        serde_json::from_str(&py_eval(
            id,
            &serde_json::to_string(&history).unwrap(),
            input,
            "{}",
        ))
        .unwrap()
    }

    /// RustPython's native-stack guard measures the real SP, a 2MB
    /// test thread trips it during interpreter bootstrap, so each test
    /// body runs on a 64MB thread. `INTERP`/`SESSIONS` are thread-local,
    /// which also isolates each test's sessions.
    fn py(f: impl FnOnce() + Send + 'static) {
        std::thread::Builder::new()
            .stack_size(64 * 1024 * 1024)
            .spawn(f)
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn prints_and_values() {
        py(|| {
            let r = eval("t1", &[], "print('hi', 2 + 3)\n40 + 2");
            assert_eq!(r["out"], "hi 5\n42\n");
            assert!(r["err"].is_null());
            assert_eq!(r["committed"], true);
        });
    }

    #[test]
    fn state_persists_in_scope() {
        py(|| {
            eval("t2", &[], "x = 7");
            let r = eval("t2", &[], "x * 6");
            assert_eq!(r["out"], "42\n");
            // …but not across cells.
            let r = eval("t3", &[], "x");
            assert!(r["err"].as_str().unwrap().contains("NameError"));
        });
    }

    #[test]
    fn exceptions_render_and_dont_commit() {
        py(|| {
            let r = eval("t4", &[], "1 / 0");
            let err = r["err"].as_str().unwrap();
            assert!(err.contains("ZeroDivisionError"), "{err}");
            assert_eq!(r["committed"], false);
            // The session survived, the next input still works.
            let r = eval("t4", &[], "'alive'");
            assert_eq!(r["out"], "'alive'\n");
        });
    }

    #[test]
    fn syntax_errors_are_errors_not_panics() {
        py(|| {
            let r = eval("t5", &[], "def broken(");
            assert!(r["err"].as_str().unwrap().contains("SyntaxError"));
            assert_eq!(r["committed"], false);
        });
    }

    #[test]
    fn multiline_and_stdlib() {
        py(|| {
            let r = eval(
                "t6",
                &[],
                "import json, math\nfor i in range(3):\n    print(i * i)\njson.dumps({'r': math.isqrt(9)})",
            );
            assert_eq!(r["out"], "0\n1\n4\n'{\"r\": 3}'\n");
        });
    }

    #[test]
    fn fresh_session_replays_history() {
        py(|| {
            // A new id replays committed history and reports each
            // replay's out/err, what the UI draws after a worker
            // restart.
            py_drop("t7");
            let r = eval("t7", &["y = 10", "print(y)"], "y + 1");
            let replays = r["replays"].as_array().unwrap();
            assert_eq!(replays.len(), 2);
            assert_eq!(replays[1]["out"], "10\n");
            assert_eq!(r["out"], "11\n");
            // Same id again: no replay, live session answers directly.
            let r = eval("t7", &["y = 10", "print(y)"], "y + 2");
            assert!(r["replays"].is_null());
            assert_eq!(r["out"], "12\n");
        });
    }

    #[test]
    fn vfs_module_imports_and_file_reads() {
        py(|| {
            let files = serde_json::json!({
                "tinypkg/__init__.py": "from .core import answer, read_note\n",
                "tinypkg/core.py": "import os\nanswer = 42\ndef read_note():\n    here = os.path.dirname(__file__)\n    with open(os.path.join(here, 'note.txt')) as f:\n        return f.read()\n",
                "tinypkg/note.txt": "hello from the page",
            });
            let src = "import tinypkg\nprint(tinypkg.answer, tinypkg.read_note())";
            let r: serde_json::Value = serde_json::from_str(&py_eval(
                "tvfs",
                "[]",
                src,
                &serde_json::to_string(&files).unwrap(),
            ))
            .unwrap();
            assert_eq!(r["out"], "42 hello from the page\n", "err: {}", r["err"]);
            assert!(r["err"].is_null(), "{}", r["err"]);
        });
    }

    #[test]
    fn inspect_reports_signatures() {
        py(|| {
            let files = serde_json::json!({
                "sigmod.py": "def f(a, b=2):\n    return a + b\n",
            });
            let files_json = serde_json::to_string(&files).unwrap();
            let r: serde_json::Value =
                serde_json::from_str(&py_inspect("tsig", "[]", &files_json, "sigmod")).unwrap();
            assert!(r["error"].is_null(), "{}", r["error"]);
            assert!(r["members"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["name"] == "f" && m["signature"] == "(a, b=2)"));
        });
    }

    fn lit_card(text: &str, kind: &str) -> String {
        let fence = format!("```{kind}");
        let at = text
            .find(&fence)
            .unwrap_or_else(|| panic!("no {kind} card"));
        let body = &text[at + fence.len()..];
        let body = body
            .strip_prefix(|c: char| c.is_whitespace() && c != '\n')
            .unwrap_or(body);
        let body = body.strip_prefix('\n').unwrap_or(body);
        body.split("\n```").next().unwrap().to_string()
    }

    fn vfs_files(text: &str) -> HashMap<String, String> {
        let mut out = HashMap::new();
        let mut name: Option<String> = None;
        let mut body = String::new();
        for line in text.lines() {
            if line.starts_with("=== ") && line.ends_with(" ===") {
                if let Some(n) = name.take() {
                    out.insert(n, body.trim_end_matches('\n').to_string());
                    body.clear();
                }
                name = Some(line[4..line.len() - 4].trim().to_string());
            } else if name.is_some() {
                body.push_str(line);
                body.push('\n');
            }
        }
        if let Some(n) = name {
            out.insert(n, body.trim_end_matches('\n').to_string());
        }
        out
    }

    #[test]
    fn vendored_depth_proofs_execute() {
        py(|| {
            let mut failures = Vec::new();
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/lessons/py1000");
            for (file, expect) in [
                ("0010-pyyaml.memex", "pyyaml ok"),
                ("0029-attrs.memex", "attrs ok"),
                ("0134-more-itertools.memex", "more-itertools ok"),
                ("0011-pluggy.memex", "pluggy ok"),
            ] {
                let page = std::fs::read_to_string(root.join(file)).unwrap();
                let files = vfs_files(&lit_card(&page, "vfs"));
                let check = lit_card(&page, "python");
                let r: serde_json::Value = serde_json::from_str(&py_eval(
                    file,
                    "[]",
                    &check,
                    &serde_json::to_string(&files).unwrap(),
                ))
                .unwrap();
                if !(r["out"].as_str().unwrap_or("").contains(expect) && r["err"].is_null()) {
                    failures.push(format!("{file}: out={} err={}", r["out"], r["err"]));
                }
            }
            assert!(failures.is_empty(), "{}", failures.join("\n\n"));
        });
    }

    #[test]
    fn empty_input_opens_session() {
        py(|| {
            let r = eval("t8", &["z = 1"], "");
            assert_eq!(r["out"], "");
            assert_eq!(r["committed"], false);
            assert_eq!(r["replays"].as_array().unwrap().len(), 1);
        });
    }
}
