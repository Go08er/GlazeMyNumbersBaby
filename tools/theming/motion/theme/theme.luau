-- The theme motion.py counts by (tools/theming/README.md, "Does motion
-- stop?"): its background prints a line each time it is drawn, with the
-- frame's `dt` in milliseconds. Nothing else is in the line: GMNB keeps each
-- different one as a note, and these are few.
return {
	api = 1,
	name = "Motion count",
	options = {
		{
			id = "kind",
			type = "choice",
			label = "Motion",
			default = "frame",
			choices = {
				{ id = "frame", label = "Every frame" },
				{ id = "drift", label = "A slow drift, on a timer" },
				{ id = "same", label = "Every frame, the picture never changing" },
			},
		},
	},
	layers = {
		background = {
			draw = function(draw, frame)
				print(string.format("motion dt=%d", math.round(frame.dt * 1000)))
				local kind = frame.ctx.options.kind
				local x = if kind == "same" then 0 else frame.time * 40 % math.max(frame.width - 60, 1)
				draw:rect(x, 0, 60, frame.height, "#3584e4")
				return if kind == "drift" then 0.5 else 0
			end,
		},
	},
}
