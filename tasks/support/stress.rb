# frozen_string_literal: true

require_relative "godot"
require_relative "stress/reload"

module Godot
  # Runs what puts the extension under load to raise the chance of a race:
  # a pass says the race did not show this time, so nothing here gates CI.
  # Backs tasks/stress.rake.
  module Stress
    CHECKS = [Reload].freeze

    module_function

    def verify!(project = PROJECT)
      Godot.log_runs do
        CHECKS.each do |check|
          Godot.report_start(check)
          check.verify!(project)
        end
      end
    end
  end
end
