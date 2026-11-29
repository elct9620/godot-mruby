# A callback whose fiber's block raises, the only frame its fiber has.
module Integration
  module Report
    class Bobbin < Godot::Node
      def _ready
        Fiber.new do
          raise "tangled thread"
        end.resume
      end
    end
  end
end
