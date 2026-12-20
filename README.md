# ZapFast בעברית

בנייה לא רשמית של [ZapFast](https://github.com/crmne/zapfast) עם ממשק בעברית ותמיכה בכתיבה מימין לשמאל, עד שהשינויים ייכנסו לגרסה הרשמית.

**להורדה:** [הגרסה האחרונה](https://github.com/MusiCode1/zapfast/releases/latest), ל־Windows ול־Linux.

## איך היא נבנית

הענף הזה מכיל רק את מה שצריך לבנייה. הקוד עצמו נלקח מהפרויקט המקורי.

- [`compose/prs.txt`](compose/prs.txt): ה־PRs שממוזגים מעל `main` של הפרויקט: [#1403](https://github.com/crmne/zapfast/pull/1403), [#1404](https://github.com/crmne/zapfast/pull/1404) ו־[#1405](https://github.com/crmne/zapfast/pull/1405) לכיווניות, ו־[#1499](https://github.com/crmne/zapfast/pull/1499) לתרגום.
- [`compose/compose.sh`](compose/compose.sh): ממזג אותם לפי הסדר. ההתנגשויות הידועות בין העברית לערבית נפתרות מ־`compose/rr-cache` באמצעות `git rerere`. התנגשות חדשה עוצרת את הבנייה.
- [`compose/patches`](compose/patches): שלושה שינויים מקומיים. הראשון מגדיר את העברית כשפה מימין לשמאל לצד הערבית. השני מאפשר לבנייה ל־Linux לרוץ לצד ה־Flatpak הרשמי. השלישי מסדר את הצעדים הממוספרים במסך הקישור מימין לשמאל. ‏#1405 לא הפך אותם.
- [`compose/fastframe`](compose/fastframe): שינוי ב־`fastframe-fonts`, ספריית הגופנים של הפרויקט. הבנייה לוקחת אותה באותה גרסה שהפרויקט מצמיד, מחילה את השינוי ומשתמשת בה במקום המקורית. השינוי מצייר עברית מודגשת במשקל הנכון. ב־Windows הוא גם מונע מ־Segoe UI Variable לצייר את נ ואת ת בגופן אחר משאר האותיות.
- [`compose/flatpak`](compose/flatpak): אורז את הבנייה ל־Linux כ־Flatpak, במזהה `io.github.musicode1.ZapFastHebrew`. כך היא מותקנת לצד ה־Flatpak הרשמי, עם נתונים משלה.
- [`.github/workflows/build.yml`](.github/workflows/build.yml): רץ כל שש שעות. הוא בונה רק כשמשהו השתנה מאז ה־Release האחרון: `main`, אחד ה־PRs או הענף הזה. הוא מריץ את הבדיקות של הפרויקט, בונה ל־Linux (גם כ־Flatpak) ול־Windows ומפרסם Release, ושומר רק את חמשת ה־Releases האחרונים.

כשהתנגשות חדשה עוצרת את הבנייה, פותרים אותה פעם אחת ב־clone מקומי עם `rerere` פעיל. אחר כך מוסיפים את התיקייה החדשה מ־`.git/rr-cache` אל `compose/rr-cache`.
