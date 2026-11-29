# A callback running a block in a fiber of its own, which calls a method,
# each of which the debugger stops in.
module Integration
  module Debugger
    class Spinner < Godot::Node
      def _ready
        fiber = Fiber.new do
          turns = 1
          turns + spin
        end
        fiber.resume
      end

      def spin
        2
      end
    end
  end
end
