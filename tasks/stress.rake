# frozen_string_literal: true

require_relative "support/stress"

desc "Raise the chance of the races the checks cannot make happen"
task :stress do
  Godot::Stress.verify!
end
