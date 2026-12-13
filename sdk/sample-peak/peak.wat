;; Smallest useful plugin: no imports, four exports.
(module
  (memory (export "memory") 2)
  (data (i32.const 0) "strong signal\n")
  (global $loud (mut i32) (i32.const 0))
  (func (export "shackstack_output") (result i32) (i32.const 0))
  (func (export "shackstack_input") (result i32) (i32.const 1024))
  (func (export "shackstack_capacity") (result i32) (i32.const 4096))
  (func (export "shackstack_process") (param $count i32) (param $rate i32) (result i32)
    (local $i i32) (local $peak f32) (local $now i32) (local $was i32)
    (block $done
      (loop $next
        (br_if $done (i32.ge_u (local.get $i) (local.get $count)))
        (local.set $peak
          (f32.max (local.get $peak)
                   (f32.abs (f32.load (i32.add (i32.const 1024) (i32.mul (local.get $i) (i32.const 4)))))))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $next)))
    (local.set $now (f32.gt (local.get $peak) (f32.const 0.25)))
    (local.set $was (global.get $loud))
    (global.set $loud (local.get $now))
    ;; Report only the rising edge.
    (if (result i32) (i32.and (local.get $now) (i32.eqz (local.get $was)))
      (then (i32.const 14))
      (else (i32.const 0)))))
