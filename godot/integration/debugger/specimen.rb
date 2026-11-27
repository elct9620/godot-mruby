# A callback whose frames a stop reads: it calls a method by an alias, which
# keeps a local of each kind a stop reads and passes one to a block taking a
# numbered parameter.
module Integration
  module Debugger
    class Specimen < Godot::Node
      def _ready
        examine
      end

      def survey
        count = 3
        ratio = 0.5
        label = "crate"
        kind = :wooden
        sealed = true
        nothing = nil
        owner = self
        [count].each do
          _1 + ratio
        end
        [label, kind, sealed, nothing, owner]
      end
      alias examine survey
    end
  end
end
