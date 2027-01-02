-- A stand-in for the tests, written for them: what Roact documents, by the one for React.
local React = require(script.Parent.React)

return {
	createElement = React.createElement,
	mount = function(element, target)
		local root = React.createRoot(target)
		root:render(element)
		return root
	end,
	update = function(tree, element)
		tree:render(element)
		return tree
	end,
	unmount = function(tree)
		tree:unmount()
	end,
}
