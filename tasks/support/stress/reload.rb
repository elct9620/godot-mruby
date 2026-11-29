# frozen_string_literal: true

module Godot
  module Stress
    # Reloads the extension in the editor of a copy of the integration-test
    # project at each fifth of a scan of thousands of new files, which asks
    # the language about each on another thread, and reads whether every
    # reload let the classes go. Whether a call is running at that instant
    # is chance, so a pass says little and a failure is a regression. On
    # Windows the old library unloads under that thread, which Godot alone
    # can make safe, so it does not run there. Part of Stress.verify!.
    module Reload
      PROBE = File.join("stress", "reload", "probe")
      # The frames the editor may run before it is ended as hung: the probe
      # ends it itself, after a scan of thousands of files.
      FRAMES = "1500"
      # What the probe prints of the reloads it made while its scan ran.
      RELOADS_LINE = /reloads while scanning: [1-9]/
      # What Godot prints when the library loaded next registers a class the
      # one before never unregistered.
      REREGISTER_LINE = "which appears to be already registered"

      module_function

      def verify!(project)
        if Gem.win_platform?
          puts "Windows unloads the old library under the scan's thread, so the reload stress does not run"
          return
        end

        Godot.copy_probe_project(project, PROBE) do |copy|
          output, = Godot.run_editor_frames(copy, FRAMES)
          verify_reloaded_cleanly!(output)
        end
      end

      # @behavior RF-028
      def verify_reloaded_cleanly!(output)
        raise "The extension did not reload while the probe's scan ran:\n#{output}" unless output.match?(RELOADS_LINE)
        return unless output.include?(REREGISTER_LINE)

        raise "The extension's classes stayed registered across a reload during the editor's scan:\n#{output}"
      end
    end
  end
end
