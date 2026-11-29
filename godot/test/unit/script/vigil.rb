module Unit
  module Script
    # Awaits a frame for the class taking it in, from a module's own method.
    module Vigil
      def keep_vigil
        await(get_tree, :process_frame)
      end
    end
  end
end
