# Lowers the priority of the shell that reads this, and so of all it starts from then on, so
# that a build or a run of the tests gives way to whoever works at the machine:
#
#   . scripts/low.sh
#
# On a machine with nothing else to do it changes nothing. The compile cache's server is
# lowered too, as it starts the compilers itself.
if [ -r "/proc/$$/winpid" ]; then
    sccache --start-server >/dev/null 2>&1 </dev/null || true
    powershell.exe -NoProfile -NonInteractive -Command \
        "@(Get-Process -Id $(cat "/proc/$$/winpid")) + @(Get-Process sccache -ErrorAction SilentlyContinue) | ForEach-Object { \$_.PriorityClass = 'BelowNormal' }" \
        >/dev/null 2>&1 </dev/null || true
else
    renice -n 10 -p "$$" >/dev/null 2>&1 || true
fi
