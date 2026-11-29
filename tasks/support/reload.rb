# frozen_string_literal: true

module Godot
  # Reloads the extension in the editor of a copy of the integration-test
  # project, under a tool script's node and a placeholder, and reads what
  # each holds and answers after, and what is left of the blocks the node
  # connected. Part of Godot.verify!.
  module Reload
    PROBE = File.join("integration", "reload", "probe")
    # The frames the editor may run before it is ended as hung: the probe
    # ends it itself, after a scan of thousands of files.
    FRAMES = "1500"
    RELOAD_LINE = "extension reloaded: 0"
    GLOW_LINE = "ember glow: 9"
    ANSWER_LINE = "ember answers: kindled at 9"
    TOLD_LINE = "the ember is told the extension reloaded"
    READY_LINE = "the ember is ready"
    WARMTH_LINE = "hearth warmth: 4"
    RELIST_LINE = "hearth lists glow: true"
    CONNECT_LINE = "ember visibility connections: 0"
    SIGNAL_CONNECT_LINE = "ember renamed connections: 0"
    # What Godot prints when the library loaded next registers a class the
    # one before never unregistered.
    REREGISTER_LINE = "which appears to be already registered"
    # Whether the probe's scan is running as the extension reloads: on
    # Windows, which unloads the old library under the scan's thread, the
    # probe scans nothing and reloads while the editor is not scanning.
    SCANNING_LINE = "scanning as the extension reloads: %s"

    module_function

    def verify!(project)
      Godot.copy_probe_project(project, PROBE) do |copy|
        output, = Godot.run_editor_frames(copy, FRAMES)
        raise "The editor did not reload the extension:\n#{output}" unless output.include?(RELOAD_LINE)

        verify_reloaded_cleanly!(output)
        verify_remade!(output)
        verify_placeholder_kept!(output)
        verify_placeholder_relisted!(output)
        verify_disconnected!(output)
        verify_signal_disconnected!(output)
      end
    end

    # @behavior RF-028
    def verify_reloaded_cleanly!(output)
      unless output.include?(format(SCANNING_LINE, !Gem.win_platform?))
        raise "The probe's scan did not run as it should while the extension reloaded:\n#{output}"
      end
      return unless output.include?(REREGISTER_LINE)

      raise "The extension's classes stayed registered across a reload during the editor's scan:\n#{output}"
    end

    # What the tool script's node is after the reload: a new object holding
    # its exported value, answering a call, told of the reload and made
    # ready only before it.
    def verify_remade!(output)
      verify_kept!(output)
      verify_answered!(output)
      verify_told!(output)
      verify_ready_once!(output)
    end

    # @behavior RF-020
    def verify_kept!(output)
      return if output.include?(GLOW_LINE)

      raise "A tool script's node lost its exported value as the extension reloaded:\n#{output}"
    end

    # @behavior RF-021
    def verify_answered!(output)
      return if output.include?(ANSWER_LINE)

      raise "A tool script's node did not answer a call after the extension reloaded:\n#{output}"
    end

    # @behavior RF-022
    def verify_told!(output)
      return if output.include?(TOLD_LINE)

      raise "A tool script's object was not told the extension reloaded:\n#{output}"
    end

    # @behavior RF-023
    def verify_ready_once!(output)
      return if output.scan(READY_LINE).size == 1

      raise "A tool script's object was not made ready exactly once across the extension's reload:\n#{output}"
    end

    # @behavior RF-024
    def verify_placeholder_kept!(output)
      return if output.include?(WARMTH_LINE)

      raise "A placeholder lost the value written to it as the extension reloaded:\n#{output}"
    end

    # @behavior RF-025
    def verify_placeholder_relisted!(output)
      return if output.include?(RELIST_LINE)

      raise "A placeholder did not list what its script exported anew after the extension reloaded:\n#{output}"
    end

    # @behavior RF-026
    def verify_disconnected!(output)
      return if output.include?(CONNECT_LINE)

      raise "A signal kept its connection to a Ruby block across the extension's reload:\n#{output}"
    end

    # @behavior RF-027
    def verify_signal_disconnected!(output)
      return if output.include?(SIGNAL_CONNECT_LINE)

      raise "A Signal kept its connection to a Ruby block across the extension's reload:\n#{output}"
    end
  end
end
