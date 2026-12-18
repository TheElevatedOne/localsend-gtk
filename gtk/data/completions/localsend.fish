# fish completion for localsend
complete -c localsend -s h -l help -d 'Show the help'
complete -c localsend -l version -d 'Print the version'
complete -c localsend -l hidden -d 'Start in the tray, without showing the window'
complete -c localsend -l self-test -d 'Build the whole UI without showing it and exit'
complete -c localsend -l screenshot -x -a 'receive send settings history request progress web about' -d 'Render a page with sample data to a PNG file'
