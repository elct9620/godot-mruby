class FirstCallTest < Minitest::Test
  # @behavior RS-110
  def test_ready_awaits_before_the_file_has_run
    assert_equal %i[ready resumed], run_first_call("bugler", :Bugler)
  end

  # @behavior RS-110
  def test_process_awaits_when_it_is_the_first_call
    assert_equal %i[process resumed], run_first_call("lamplighter", :Lamplighter)
  end

  # @behavior RS-110
  def test_ready_awaits_through_a_module_whose_file_has_not_run
    refute Unit::Script.const_defined?(:Vigil, false)

    assert_equal %i[ready resumed], run_first_call("watchman", :Watchman)
  end

  private

  # What the node of the script `name` noted once its first call, made as it
  # enters the tree before its file has run, had a few frames to wait.
  def run_first_call(name, constant)
    refute Unit::Script.const_defined?(constant, false)
    node = Godot::Node.new
    node.set_script(Godot::ResourceLoader.load("res://test/unit/script/#{name}.rb"))
    add_child_autofree(node)
    wait_process_frames(3)
    node.log
  end
end
