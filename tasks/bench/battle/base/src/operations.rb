# Times each kind of call a game makes, many times over, and prints the
# nanoseconds of one: Ruby's own method, the engine's methods and
# properties, an engine singleton's method, a utility function, the
# engine's Vector2, Vector3 and Color, a String each way, and a signal
# into Ruby. The loop's own time is printed too, for the bench to take
# away.
class Operations < Godot::Node2D
  REPEATS = 100_000

  signal :pinged

  def _ready
    v = Godot::Vector2.new(1, 2)
    w = Godot::Vector2.new(3, 4)
    u = Godot::Vector3.new(1, 2, 3)
    t = Godot::Vector3.new(3, 4, 5)
    from = v.x
    to = w.x
    connect(:pinged, method(:noop))
    measure("loop") { REPEATS.times { nil } }
    measure("ruby_call") { REPEATS.times { noop } }
    measure("engine_call") { REPEATS.times { get_child_count } }
    measure("position_get") { REPEATS.times { position } }
    measure("position_set") { REPEATS.times { self.position = v } }
    measure("member_set") { REPEATS.times { position.y = 5.0 } }
    measure("singleton_call") { REPEATS.times { Godot::Engine.get_process_frames } }
    measure("utility_call") { REPEATS.times { Godot.lerp(from, to, 0.5) } }
    measure("vector_new") { REPEATS.times { Godot::Vector2.new(1, 2) } }
    measure("color_new") { REPEATS.times { Godot::Color.new(1, 0, 0) } }
    measure("vector_add") { REPEATS.times { v + w } }
    measure("vector_x") { REPEATS.times { v.x } }
    measure("vector_length") { REPEATS.times { v.length } }
    measure("vector_dot") { REPEATS.times { v.dot(w) } }
    measure("vector3_new") { REPEATS.times { Godot::Vector3.new(1, 2, 3) } }
    measure("vector3_add") { REPEATS.times { u + t } }
    measure("string_result") { REPEATS.times { get_class } }
    measure("string_argument") { REPEATS.times { is_class("Node2D") } }
    measure("signal_emit") { REPEATS.times { emit_signal(:pinged) } }
    get_tree.quit
  end

  def noop; end

  def measure(name)
    start = Godot::Time.get_ticks_usec
    yield
    puts "op #{name} #{(Godot::Time.get_ticks_usec - start) * 1000.0 / REPEATS}"
  end
end
