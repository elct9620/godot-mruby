# A tool script, whose node keeps its exported value, answers a call and is
# told of the reload once the extension reloads under it, and whose blocks
# connected to its node's signals are disconnected before.
module Integration
  module Reload
    module Probe
      class Ember < Godot::Node2D
        tool

        export :glow, 3

        def _ready
          puts "the ember is ready"
          connect(:visibility_changed, proc { puts "the ember's visibility changed" })
          Godot::Signal.new(self, :renamed).connect(proc { puts "the ember was renamed" })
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
