--!strict
-- Records where every loose part of the Physics place goes when Studio plays it.
--
-- It is not part of the place. To make a record: put this file in
-- ServerScriptService as a Script and press Play. It prints the record to the
-- output, which Studio also writes to its log file; `python extract.py <log file>`
-- then writes the files to `record/`. Take the script out before saving the place.
--
-- One file per station, each line one of:
--   I,<key>,<value>                 about the run: the Studio version, gravity,
--                                    samples a second, and how long it ran
--   P,<id>,<path>                    a loose part, its path below the station
--   T,<seconds>                      the simulated time of the lines that follow
--   M,<id>,x,y,z,qx,qy,qz,qw         the part's position and rotation, when it has
--                                    moved since its last M line
--   X,<id>                           the part is gone: it fell below
--                                    FallenPartsDestroyHeight
-- The first T is 0: the place as saved. A part with no line at a time has not moved.

local EVERY = 3 -- frames between samples: 20 a second
local DURATION = 20 -- seconds of simulated time
local MOVED = 0.002 -- studs
local TURNED = 0.0005 -- of a unit axis

local RunService = game:GetService("RunService")
local Players = game:GetService("Players")

-- No character: nothing but the server owns a part, and nothing walks into one.
Players.CharacterAutoLoads = false

type Tracked = { part: BasePart, id: number, last: CFrame, lines: { string } }

local stations = workspace:WaitForChild("Stations")
local tracked: { Tracked } = {}
local files: { { name: string, lines: { string } } } = {}

local function slug(name: string): string
	return (name:lower():gsub("[^%w]+", "-"):gsub("^%-", ""):gsub("%-$", ""))
end

local function row(id: number, cf: CFrame): string
	local axis, angle = cf:ToAxisAngle()
	local s = math.sin(angle / 2)
	local p = cf.Position
	return string.format(
		"M,%d,%.3f,%.3f,%.3f,%.4f,%.4f,%.4f,%.4f",
		id, p.X, p.Y, p.Z, axis.X * s, axis.Y * s, axis.Z * s, math.cos(angle / 2)
	)
end

local nextId = 0
for _, station in stations:GetChildren() do
	local lines: { string } = {}
	local found: { Tracked } = {}
	for _, d in station:GetDescendants() do
		if d:IsA("BasePart") and not d.Anchored then
			nextId += 1
			local path = d.Name
			local parent = d.Parent
			while parent and parent ~= station do
				path = parent.Name .. "/" .. path
				parent = parent.Parent
			end
			table.insert(lines, string.format("P,%d,%s", nextId, path))
			table.insert(found, { part = d, id = nextId, last = d.CFrame, lines = lines })
		end
	end
	table.insert(lines, "T,0")
	for _, t in found do
		table.insert(lines, row(t.id, t.last))
		table.insert(tracked, t)
	end
	table.insert(files, { name = slug(station.Name), lines = lines })
end

local frame, simTime, lowestFps = 0, 0, math.huge
local started = os.clock()
local connection: RBXScriptConnection

local function send()
	local about = {
		"I,studio," .. version(),
		"I,gravity," .. workspace.Gravity,
		"I,samples_per_second," .. 60 / EVERY,
		"I,simulated_seconds," .. string.format("%.3f", simTime),
		"I,frames," .. frame,
		"I,wall_seconds," .. string.format("%.3f", os.clock() - started),
		"I,lowest_physics_fps," .. string.format("%.1f", lowestFps),
	}
	-- One print per piece of a file: RECORD|<file>|<piece>|<lines joined by ;>
	local printed = 0
	for _, file in files do
		local lines = table.clone(about)
		table.move(file.lines, 1, #file.lines, #lines + 1, lines)
		local piece, from = 0, 1
		while from <= #lines do
			local to, size = from, #lines[from]
			while to < #lines and size + #lines[to + 1] < 700 do
				to += 1
				size += #lines[to] + 1
			end
			print(string.format("RECORD|%s|%d|%s", file.name, piece, table.concat(lines, ";", from, to)))
			piece += 1
			from = to + 1
			printed += 1
			if printed % 40 == 0 then
				task.wait()
			end
		end
		print(string.format("RECORD|%s|end|%d", file.name, piece))
	end
	print("recorder: sent " .. #files .. " files")
	workspace:SetAttribute("RecorderDone", true)
end

connection = RunService.PostSimulation:Connect(function(dt: number)
	frame += 1
	simTime += dt
	if frame > 60 then
		lowestFps = math.min(lowestFps, workspace:GetRealPhysicsFPS())
	end
	if frame % EVERY ~= 0 then
		return
	end
	local stamp = string.format("T,%.4f", simTime)
	local stamped: { [{ string }]: boolean } = {}
	for i = #tracked, 1, -1 do
		local t = tracked[i]
		local line: string? = nil
		if not t.part:IsDescendantOf(workspace) then
			line = "X," .. t.id
			table.remove(tracked, i)
		else
			local cf, last = t.part.CFrame, t.last
			if
				(cf.Position - last.Position).Magnitude > MOVED
				or (cf.XVector - last.XVector).Magnitude > TURNED
				or (cf.YVector - last.YVector).Magnitude > TURNED
			then
				t.last = cf
				line = row(t.id, cf)
			end
		end
		if line then
			if not stamped[t.lines] then
				stamped[t.lines] = true
				table.insert(t.lines, stamp)
			end
			table.insert(t.lines, line)
		end
	end
	if simTime >= DURATION then
		connection:Disconnect()
		task.spawn(send)
	end
end)
