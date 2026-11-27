# Stops a run of the test panel as it starts, before the runner reads the
# panel's run file, and prints whether the file was there at the stop and
# remains once the panel saw it. Then runs one test directory from the panel
# and prints what the panel lists, activates the first row and prints the
# line the script editor opened.
module Integration
  module Panel
    module Probe
      class PanelProbe < Godot::EditorPlugin
        tool

        DIRECTORY = "res://integration/runner/failures/assertion".freeze
        RUN_FILE = "user://godot_mruby/run.json".freeze
        PRESS_FRAME = 30
        # Frames the panel is given to see the stopped run end.
        SETTLE_FRAMES = 10
        LOOK_INTERVAL = 30

        def _ready
          @frames = 0
        end

        def _process(_delta)
          @frames += 1
          panel = (@panel ||= find_panel(get_tree.root))
          return unless panel

          if @frames == PRESS_FRAME
            press(panel)
          elsif @frames == PRESS_FRAME + 1
            stop_run
          elsif @frames == PRESS_FRAME + 1 + SETTLE_FRAMES
            puts "panel run file left: #{Godot::FileAccess.file_exists(RUN_FILE)}"
            press(panel)
            @pressed = true
          elsif @pressed && !@opened && (@frames % LOOK_INTERVAL).zero?
            look(panel)
          end
        end

        def stop_run
          puts "panel run file at the stop: #{Godot::FileAccess.file_exists(RUN_FILE)}"
          Godot::EditorInterface.stop_playing_scene
        end

        def press(panel)
          directories = panel.find_children("*", "OptionButton", true, false).first
          directories.item_count.times do |index|
            directories.select(index) if directories.get_item_text(index) == DIRECTORY
          end
          button_by_text(panel, "Run").emit_signal(:pressed)
        end

        def look(panel)
          tree = panel.find_children("*", "Tree", true, false).first
          root = tree.get_root
          return if Godot::EditorInterface.is_playing_scene || root.nil? || root.get_child_count.zero?

          print_rows(panel, root)
          root.get_child(0).select(0)
          tree.emit_signal(:item_activated)
          @opened = true
          print_opened
        end

        def print_rows(panel, root)
          puts "panel status: #{panel.find_children('*', 'Label', true, false).first.text}"
          root.get_children.each do |row|
            puts "panel row: #{row.get_text(0)} | #{row.get_text(1)} | #{row.get_text(2)}"
          end
        end

        def print_opened
          editor = Godot::EditorInterface.get_script_editor
          code = editor.get_current_editor.get_base_editor
          puts "panel opened: #{editor.get_current_script.resource_path}:#{code.get_caret_line + 1} " \
               "shown: #{editor.is_visible_in_tree}"
        end

        def button_by_text(panel, text)
          panel.find_children("*", "Button", true, false).find { |button| button.text == text }
        end

        def find_panel(node)
          return node if node.get_class == "RubyTestPanel"

          node.get_children(true).each do |child|
            found = find_panel(child)
            return found if found
          end
          nil
        end
      end
    end
  end
end
