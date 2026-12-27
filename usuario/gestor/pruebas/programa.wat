;; Lo que prueba wasmi: una función a la que se llama por su nombre, y un programa WASI
;; que enseña un archivo de la carpeta que se le deja ver.
(module
  (import "wasi_snapshot_preview1" "path_open"
    (func $path_open (param i32 i32 i32 i32 i32 i64 i64 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "fd_read"
    (func $fd_read (param i32 i32 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "fd_write"
    (func $fd_write (param i32 i32 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "proc_exit" (func $proc_exit (param i32)))
  (memory (export "memory") 1)
  (data (i32.const 64) "receta.txt")

  (func $fibonacci (export "fibonacci") (param $n i64) (result i64)
    (if (result i64) (i64.lt_u (local.get $n) (i64.const 2))
      (then (local.get $n))
      (else (i64.add
        (call $fibonacci (i64.sub (local.get $n) (i64.const 1)))
        (call $fibonacci (i64.sub (local.get $n) (i64.const 2)))))))

  ;; En 0 está el trozo de memoria que se lee o se escribe (dónde y cuánto), en 8 lo que
  ;; se ha leído y en 12 el archivo abierto.
  (func (export "_start") (local $error i32)
    (local.set $error (call $path_open
      (i32.const 3) (i32.const 0) (i32.const 64) (i32.const 10) (i32.const 0)
      (i64.const 2) (i64.const 0) (i32.const 0) (i32.const 12)))
    (if (local.get $error) (then (call $proc_exit (local.get $error))))
    (i32.store (i32.const 0) (i32.const 1024))
    (i32.store (i32.const 4) (i32.const 4096))
    (local.set $error (call $fd_read
      (i32.load (i32.const 12)) (i32.const 0) (i32.const 1) (i32.const 8)))
    (if (local.get $error) (then (call $proc_exit (local.get $error))))
    (i32.store (i32.const 4) (i32.load (i32.const 8)))
    (drop (call $fd_write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 8)))))
