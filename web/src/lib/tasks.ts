// What Spool does by itself: the name each task goes by, what it is called, and what it does.
export const TASKS: [string, string, string][] = [
  ['rss', 'Read indexer feeds', 'Checks every indexer for new releases the library wants, every 15 minutes.'],
  ['backlog', 'Search for missing titles', 'Searches a few missing titles, least recently searched first, every six hours.'],
  ['refresh', 'Refresh details', 'Updates titles and episode lists from TMDB and TVmaze.'],
  ['scan', 'Rescan library folders', 'Finds files added or removed outside Spool. Changes the catalog only.'],
  ['housekeeping', 'Back up and tidy', 'Writes a database backup and empties recycle folders older than a week.'],
  ['plex', 'Read Plex', "Matches Plex's films and shows to titles in Spool."],
  ['anime', 'Read AniList', 'Finds which titles are anime and reads their format, names and relations from AniList.'],
  ['subtitles', 'Find missing subtitles', 'Looks for subtitles in the languages chosen for a few files that lack them, keeping only ones in time with the film.'],
  ['music', 'Read the music folders', 'Finds albums added or removed in the music folders.'],
  ['music_wants', 'Get wanted albums', 'Looks for each wanted album and downloads the best release.'],
  ['books', 'Get wanted books', 'Looks for each wanted book and audiobook, and downloads it.'],
  ['videos', 'Look at followed channels', 'Fetches what followed channels have posted since they were last looked at.'],
  ['lists', 'Read followed lists', 'Adds the films put on followed Letterboxd lists since they were last read.'],
];
