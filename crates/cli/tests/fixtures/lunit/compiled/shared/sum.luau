return function(a, b)
	if a > 100 then
		error("too large")
	end
	return a + b
end
