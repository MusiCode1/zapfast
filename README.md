# ZapFast Plus

בנייה לא רשמית של [ZapFast](https://github.com/crmne/zapfast) מ־`main` העדכני, עם פתיחה של שיחה, או של חשבון נוסף, בחלון נפרד, עד שהפרויקט יוסיף חלונות משלו ([#578](https://github.com/crmne/zapfast/issues/578)). הבנייה התחילה כ־"ZapFast בעברית", אבל העברית והתמיכה בכתיבה מימין לשמאל כבר נמצאות בגרסאות הרשמיות, החל מ־v0.23.0-beta.1.

**להורדה:** [הגרסה האחרונה](https://github.com/MusiCode1/zapfast/releases/latest), ל־Windows, ל־macOS ול־Linux.

## איך היא נבנית

הענף הזה מכיל רק את מה שצריך לבנייה. הקוד עצמו נלקח מהפרויקט המקורי.

- [`compose/prs.txt`](compose/prs.txt): ה־PRs שממוזגים מעל `main` של הפרויקט. כרגע רק [#1674](https://github.com/crmne/zapfast/pull/1674), שמשלים את התרגום. ‏#1403, ‏#1404, ‏#1405 ו־#1499 כבר ב־`main`.
- [`compose/compose.sh`](compose/compose.sh): ממזג אותם לפי הסדר. הוא מדלג על PR שכבר נמצא ב־`main`: PR שמוזג, או PR שקומיט ב־`main` נושא את המספר שלו בסוף הכותרת, כמו "(#788)". כך המתחזק מכניס PRs, ולעיתים משאיר אותם פתוחים. PR שנסגר בלי מיזוג ובלי קומיט כזה עוצר את הבנייה, כדי שהשינויים שלו לא ייעלמו בשקט. ההתנגשויות הידועות, בין ה־PRs ומול `main`, נפתרות מ־`compose/rr-cache` באמצעות `git rerere`. התנגשות חדשה עוצרת את הבנייה.
- [`compose/patches`](compose/patches): שלושה שינויים מקומיים. `20-separate-copy` מאפשר לבנייה ל־Linux לרוץ לצד ה־Flatpak הרשמי. `30-linked-device-name` קורא לה "ZapFast Plus" ברשימת המכשירים המקושרים בטלפון. `40-extra-windows` מוסיף "פתיחה בחלון חדש" לתפריט של שיחה, ופתיחה של חשבון אחר בחלון חדש לבורר החשבונות. הקוד שלו נמצא בתיקייה נפרדת, `src/app/windows`: שבעה מודולים של לוגיקה בלי I/O, מודול של הטקסטים, מודול שמחזיק את הסמלים שכל החלונות מציירים, ומודול אחד שמחבר אותם לאפליקציה. בקוד של הפרויקט הוא רק מוסיף 19 שורות שקוראות לו, בארבעה קבצים, ולא משנה שורה קיימת, כדי שהמיזוג מול `main` יישאר פשוט. הענף [`feature/extra-windows`](https://github.com/MusiCode1/zapfast/tree/feature/extra-windows) מכיל אותו עם הבדיקות שלו.
- [`compose/fastframe`](compose/fastframe): שינוי ב־`fastframe-fonts`, ספריית הגופנים של הפרויקט. הבנייה לוקחת אותה באותה גרסה שהפרויקט מצמיד, מחילה את השינוי ומשתמשת בה במקום המקורית. השינוי מצייר עברית מודגשת במשקל הנכון. ב־Windows הוא גם מונע מ־Segoe UI Variable לצייר את נ ואת ת בגופן אחר משאר האותיות.
- [`compose/flatpak`](compose/flatpak): אורז את הבנייה ל־Linux כ־Flatpak, במזהה `io.github.musicode1.ZapFastPlus`. כך היא מותקנת לצד ה־Flatpak הרשמי, עם נתונים משלה. ה־AppImage משתמש באותו קובץ desktop.
- [`.github/workflows/build.yml`](.github/workflows/build.yml): רץ כל שש שעות. הוא בונה רק כשמשהו השתנה מאז ה־Release האחרון: `main`, אחד ה־PRs או הענף הזה. הוא מריץ את הבדיקות של הפרויקט, בונה ל־Linux (גם כ־Flatpak וכ־AppImage), ל־Windows ול־macOS. הוא מפרסם Release בלי לחכות ל־macOS, וקובץ ה־dmg מצטרף אליו כשהבנייה למק מסתיימת. הוא שומר רק את חמשת ה־Releases האחרונים.

כשהתנגשות חדשה עוצרת את הבנייה, פותרים אותה פעם אחת ב־clone מקומי עם `rerere` פעיל. אחר כך מוסיפים את התיקייה החדשה מ־`.git/rr-cache` אל `compose/rr-cache`. ‏`rerere` שומר את כל הקובץ הפתור, ולכן אפשר לתקן בו גם שורות מחוץ להתנגשות. תיקון בקובץ שלא התנגש נכנס ל־`compose/patches`.
