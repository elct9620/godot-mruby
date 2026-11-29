module Unit
  module Script
    # Writes no `await` in `_ready`, the first method Godot calls on it: the
    # method of the module it takes in waits.
    class Watchman < Godot::Node
      include Vigil

      attr_reader :log

      def _ready
        @log = [:ready]
        keep_vigil
        @log << :resumed
      end
    end
  end
end
