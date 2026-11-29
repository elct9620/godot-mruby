# A node script the editor gives a placeholder, which keeps the value written
# to it once the extension reloads under it.
module Integration
  module Reload
    module Probe
      class Hearth < Godot::Node2D
        export :warmth, 1
      end
    end
  end
end
