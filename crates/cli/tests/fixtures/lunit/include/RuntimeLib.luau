-- A stand-in of our own for the library roblox-ts compiles against: the two functions of it
-- that the runner uses. A module finds it under itself in `_G`, as compiled modules do.
local TS = {}

function TS.import(_, module, ...)
	for _, name in { ... } do
		module = module:WaitForChild(name)
	end
	_G[module] = TS
	return require(module)
end

function TS.await(value)
	return value
end

return TS
