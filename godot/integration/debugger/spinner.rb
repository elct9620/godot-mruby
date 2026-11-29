# A callback running a block in a fiber of its own, which the debugger stops
# in.
module Integration
  module Debugger
    class Spinner < Godot::Node
      def _ready
        fiber = Fiber.new do
          turns = 1
          turns + 1
        end
        fiber.resume
      end
    end
  end
end
