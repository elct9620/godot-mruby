module Unit
  module Script
    # Defines no `_ready`, so `_process` is the first method Godot calls on
    # it; its first call awaits a frame, noting each step.
    class Lamplighter < Godot::Node
      attr_reader :log

      def _process(_delta)
        return if @log

        @log = [:process]
        await(get_tree, :process_frame)
        @log << :resumed
      end
    end
  end
end
