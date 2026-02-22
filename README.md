# fdate - a TUI calendar for scripting

I could not find a text-only, shell TUI calender widget that I could shove into
shell pipelines to let the user (=myself) input dates.

So here's fdate, a command line date picker. 

Shows three months, on 'enter', pushes the date to stdout and returns exit code
0. Exit code 1 on 'escape/ctrl-c'. Perfect to use in shell scripts. 

Date can be preset, just pass YYYY-MM-DD on command line.

Decent keyboard navigation. No mouse input. Can go next/last "day of the
week"/week/month/year with a single keypress (letters for days, shift-letter for previous 
day. Left-right for days, page-up/down for months, home/end for years).
One press keys for today (.) tomorrow (>), yesterday (<), default date (,).

Numeric input of arbitrary dates. Use 'tab' to skip year/month when typing. 

Doesn't allow you to type invalid dates, such as the 31st of February, or the 13th month. 

Optionally reverse YYYY-MM-DD to dd.mm.yyyy in interactive (but not in command line arguments /output).
Most of the time, the date you want is in the current year after all.

Can be used to show data from the selected date (using `--search-command`). Can
highlight dates (`--highlight=YYYY-MM-DD`).  Can show an arbitrary title / input string (`--title=...`).

Pass `--help` for all options.

Uses ISO formated dates (YYYY-mm-dd) exclusively. Shows (ISO)
week number. Years go over 9000. Digit year input does max four digits.

The decamillenium ends on a Sunday, apparently. The year 9999 ends on a Friday though.

![fdate demonstration gif](./docs/demo.gif)


## fdate-singleday

Later, I wanted something that shows a single day, in color full blocks.

So in the same scriptable, extensible spirit of fdate,
we now have fdate-singleday:

![fdate-singleday demonstration gif](./docs/singleday.gif)

Refer to --help for the full list of options.

Give it a `--query='<command> {}'`  and it will parse time blocks
from it's output. {} is replaced with the date queried, and changing
the date will rerun the command. Can be as simple as 'cat {}.txt'.

Supports variable start times, stop times and block lengths.
Colors can assigned by @tag, use --tag-colors=sometag=#rrggbb.
Default colors for unassigned tags are consistently associated to
--colors (a comma separated list of #rgb).

Tags @start and @stop are special, don't get an entry, but a nice
little arrow and a text below the hour with the exact time.


Keyboard input is mostly the same as for fdate, with regards to 
day navigation. Up/down select a time. Number input starts with time. 
Output is the chosen <yy-mm-dd> <hh:MM>.




