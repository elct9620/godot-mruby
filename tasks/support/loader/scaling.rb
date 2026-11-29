# frozen_string_literal: true

require "tmpdir"

require_relative "../bench"

module Godot
  module Loader
    # Plays the bench scene in a generated project and in one twenty times its
    # size, and holds reading a name the engine hands Ruby to the same time:
    # the names the project gives the realm grow with it, and a name looked
    # up among them anew at each read would slow with them. Both projects
    # time the same number of reads, so each keeps its fastest run. Part of
    # Loader.verify!.
    module Scaling
      SIZES = [20, 400].freeze
      # How many times as long the larger project's reads may take, for the
      # noise of a run.
      ALLOWANCE = 2
      # How many times the projects are measured while the larger stays past
      # the allowance, so a run slowed once by a loaded machine is not read
      # as growth.
      ATTEMPTS = 3

      module_function

      def verify!(project)
        verify_name_read!(measure_fastest(project))
      end

      # @behavior RV-051
      def verify_name_read!((small, large))
        return if flat?(small, large)

        raise "Reading a node's name took #{large} µs in #{SIZES.last} files against #{small} µs in " \
              "#{SIZES.first}, more than #{ALLOWANCE} times as long"
      end

      # Each size's fastest read of a name, measured again while the larger
      # stays past the allowance, up to ATTEMPTS times.
      def measure_fastest(project)
        reads = measure_sizes(project)
        (ATTEMPTS - 1).times do
          break if flat?(*reads)

          reads = reads.zip(measure_sizes(project)).map(&:min)
        end
        reads
      end

      def measure_sizes(project)
        SIZES.map { |files| measure(project, files).fetch("name_get") }
      end

      def flat?(small, large)
        large <= small * ALLOWANCE
      end

      # What Ruby timed in a generated project of `files` library files, with
      # the addon of `source`.
      def measure(source, files)
        Dir.mktmpdir do |project|
          Bench::Project.generate(project, files, source)
          Bench.play(project)
        end
      end
    end
  end
end
