# Finding terminal output

Press Ctrl+Shift+F or choose the magnifying glass in the terminal header. Enter selects the next match. Shift+Enter selects the previous one. The counter shows the selected match and the total at the last search. Both directions wrap.

Search reads the current terminal buffer, including retained scrollback. It matches literal, case-sensitive text up to 1024 characters across soft wraps. A newline or concealed cell ends a match. New output is included the next time you search.

Esc closes the search bar and leaves the match selected for Ctrl+Shift+C. Switching tabs clears the query. Search text stays in memory and never goes to the shell.
