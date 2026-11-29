# A tool script, whose node keeps its exported value, answers a call and is
# told of the reload once the extension reloads under it.
module Integration
  module Reload
    module Probe
      class Ember < Godot::Node2D
        tool

        export :glow, 3

        def _ready
          puts "the ember is ready"
        end

        def _notification(what)
          puts "the ember is told the extension reloaded" if what == Godot::Object::NOTIFICATION_EXTENSION_RELOADED
        end

        def kindle
          "kindled at #{glow}"
        end
      end
    end
  end
end
