# frozen_string_literal: true

module Godot
  module Debugger
    # Reads what a stop lists of where the Ruby stands: each frame's method,
    # line and locals. Part of Debugger.verify!.
    module Inspection
      SPECIMEN = "res://integration/debugger/specimen.rb"
      SPINNER = "res://integration/debugger/spinner.rb"
      # A break in a block of a method called by an alias, its stack listed,
      # then its locals.
      NAMED = { breakpoint: "#{SPECIMEN}:20", commands: %w[bt lv c] }.freeze
      # The stack at that break: the block, then the method it runs in, each
      # in the method's name, then the callback.
      NAMED_STACK = ["*Frame 0 - #{SPECIMEN}:20 in function 'survey'",
                     " Frame 1 - #{SPECIMEN}:19 in function 'survey'",
                     " Frame 2 - #{SPECIMEN}:8 in function '_ready'"].freeze
      # The block's locals, its numbered parameter first, then the method's,
      # each value a stop reads shown as it is and the node as unreadable.
      LOCALS = ["_1: 3", "count: 3", "ratio: 0.5", "label: crate", "kind: wooden", "sealed: true",
                "nothing: <null>", "owner: (unreadable at a stop)"].freeze
      # A break in a block a fiber runs, its stack listed: the block alone,
      # which a fiber's first frame names for no method.
      FIBER = { breakpoint: "#{SPINNER}:8", commands: %w[bt c] }.freeze
      FIBER_STACK = ["*Frame 0 - #{SPINNER}:8 in function ''"].freeze
      # A break in a method the fiber's block calls, its stack listed: the
      # method, then the block it was called from.
      FIBER_CALL = { breakpoint: "#{SPINNER}:15", commands: %w[bt c] }.freeze
      FIBER_CALL_STACK = ["*Frame 0 - #{SPINNER}:15 in function 'spin'",
                          " Frame 1 - #{SPINNER}:9 in function ''"].freeze

      module_function

      def verify!(project)
        verify_named!(project)
        verify_fiber!(project)
        verify_fiber_call!(project)
      end

      # @behavior SA-011 SA-012
      def verify_named!(project)
        lines = Debugger.debug(project, NAMED)
        return if follows?(lines, NAMED_STACK) && follows?(lines, LOCALS)

        raise "The debugger did not name the stack and locals at #{NAMED[:breakpoint]}:\n#{lines.join("\n")}"
      end

      # @behavior SA-013
      def verify_fiber!(project)
        lines = Debugger.debug(project, FIBER)
        return if stacked?(lines, FIBER_STACK)

        raise "The debugger did not list the fiber's block at #{FIBER[:breakpoint]}:\n#{lines.join("\n")}"
      end

      # @behavior SA-014
      def verify_fiber_call!(project)
        lines = Debugger.debug(project, FIBER_CALL)
        return if stacked?(lines, FIBER_CALL_STACK)

        raise "The debugger did not list the fiber's block below #{FIBER_CALL[:breakpoint]}:\n#{lines.join("\n")}"
      end

      # Whether `lines` lists `stack` and no frame after it, at their end too.
      # @behavior SA-004
      def stacked?(lines, stack)
        (lines + [""]).each_cons(stack.size + 1).any? { |*frames, after| frames == stack && !after.include?("Frame") }
      end

      # Whether `lines` holds `expected`, one line after another.
      def follows?(lines, expected)
        lines.each_cons(expected.size).include?(expected)
      end
    end
  end
end
