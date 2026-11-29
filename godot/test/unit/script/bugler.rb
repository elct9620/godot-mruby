module Unit
  module Script
    # Awaits a frame in `_ready`, the first method Godot calls on it, noting
    # each step.
    class Bugler < Godot::Node
      attr_reader :log

      def _ready
        @log = [:ready]
        await(get_tree, :process_frame)
        @log << :resumed
      end
    end
  end
end
