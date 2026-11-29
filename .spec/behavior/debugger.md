# Debugger

How a game run under Godot's debugger stops its Ruby: at a breakpoint, and line by line as the debugger steps, with the stack of Ruby frames it stopped in, as GDScript stops. The editor and debug exports stop; a release export never does, so it pays nothing for it.

### What a stop does not show

- A stop runs no Ruby, so it names only what the project's files spell: a method or symbol whose name Ruby makes as it runs goes unnamed.
- A local's value shows as it is only for `nil`, `true`, `false`, an Integer, a Float, a String and a symbol; any other object shows as unreadable.
- A stop shows no members or globals and evaluates no expression.
- A step into a method that takes arguments stops at its `def` line, where mruby takes them in, before its body.
- A one-line block or loop stops once on its line, not at each pass.
- A stop in a fiber lists the fiber's own frames, not the ones that resumed it.
- A fiber's block is named for no method.
- A step counts no call across a fiber's `resume`: stepping over it stops in the block, stepping out of the block runs on, and a breakpoint on its line stops again as it returns.

## Includes

- `rust/src/debugger.rs`
- `rust/src/realm/debugger.rs`
- `tasks/support/debugger.rb`
- `tasks/support/debugger/inspection.rb`

## `SA-001` A breakpoint stops the Ruby at its line

| Step | Statement |
| --- | --- |
| Given | a node script with a breakpoint on a line its callback runs |
| When | the scene runs under the debugger |
| Then | the debugger breaks at the script's `res://` path and that line |

## `SA-002` A step stops at the next line of the frame

| Step | Statement |
| --- | --- |
| Given | the debugger stopped at a line that calls no method |
| When | the debugger steps |
| Then | it breaks at the frame's next line |

## `SA-003` A step into a call stops where the called method starts

| Step | Statement |
| --- | --- |
| Given | the debugger stopped at a line calling a Ruby method |
| When | the debugger steps |
| Then | it breaks in the called method, at the line it starts on |

## `SA-004` A stop's stack holds each Ruby frame, nearest first

| Step | Statement |
| --- | --- |
| Given | the debugger stopped in a method a callback called |
| When | the debugger lists the stack |
| Then | it lists the method's line, then the callback's line that called it, and no other frame |

## `SA-005` Stepping out stops at the caller's next line

| Step | Statement |
| --- | --- |
| Given | the debugger stopped in a method a callback called |
| When | the debugger steps out |
| Then | it breaks at the callback's line after the call |

## `SA-006` Stepping over a call stops at the frame's next line

| Attribute | Value |
| --- | --- |
| relates | `SA-003` |

| Step | Statement |
| --- | --- |
| Given | the debugger stopped at a line calling a Ruby method |
| When | the debugger steps over it |
| Then | it breaks at the frame's next line, not in the method |

## `SA-007` Continuing runs the Ruby on to its end

| Step | Statement |
| --- | --- |
| Given | the debugger stopped at a breakpoint no line after it holds |
| When | the debugger continues |
| Then | the callback runs to its end without breaking again |

## `SA-008` A release export never stops at a breakpoint

| Step | Statement |
| --- | --- |
| Given | a game exported with a node script, and a breakpoint on a line its callback runs |
| When | the release export template plays it under the debugger |
| Then | the callback runs to its end without breaking |

## `SA-009` A debug export stops at its breakpoints

| Attribute | Value |
| --- | --- |
| relates | `SA-001` |

| Step | Statement |
| --- | --- |
| Given | a game exported with a node script, and a breakpoint on a line its callback runs |
| When | the debug export template plays it under the debugger |
| Then | the debugger breaks at that line and steps through the callback as the editor's does |

## `SA-010` A step never stops in the extension's own Ruby

| Attribute | Value |
| --- | --- |
| relates | `SA-003` |

| Step | Statement |
| --- | --- |
| Given | the debugger stopped at a line whose constant loads its file by name |
| When | the debugger steps |
| Then | it breaks at the loaded file's first line, not in the extension's loader |

## `SA-011` A stop's stack names each frame's method

| Attribute | Value |
| --- | --- |
| relates | `SA-004` |

| Step | Statement |
| --- | --- |
| Given | the debugger stopped in a block of a method a callback called by an alias |
| When | the debugger lists the stack |
| Then | the block's and the method's frames name the method as defined, and the callback's frame names the callback |

## `SA-012` A stop lists each frame's local variables

| Step | Statement |
| --- | --- |
| Given | the debugger stopped in a block taking a numbered parameter, in a method holding a local of each kind a stop reads and a node |
| When | the debugger lists the locals |
| Then | it lists the block's parameter, then each of the method's locals with its value, and the node as unreadable |

## `SA-013` A stop in a fiber's block lists the block's frame

| Attribute | Value |
| --- | --- |
| relates | `SA-004` |

| Step | Statement |
| --- | --- |
| Given | the debugger stopped in a block a callback runs with `Fiber.new` |
| When | the debugger lists the stack |
| Then | it lists the block's line, and no other frame |

## `SA-014` A stop in a method a fiber's block calls lists the block below it

| Attribute | Value |
| --- | --- |
| relates | `SA-013` |

| Step | Statement |
| --- | --- |
| Given | the debugger stopped in a method a block a callback runs with `Fiber.new` calls |
| When | the debugger lists the stack |
| Then | it lists the method's line, then the block's line, and no other frame |
