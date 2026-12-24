בנייה לא רשמית של [ZapFast](https://github.com/crmne/zapfast), לקוח WhatsApp למחשב, עם ממשק בעברית ותמיכה בכתיבה מימין לשמאל. השינויים כבר ב־`main` של הפרויקט, אבל עוד לא יצאו בגרסה רשמית. הבנייה נוצרת אוטומטית מ־`main` של הפרויקט, עם ה־PRs שברשימה למטה.

**Windows:** מורידים את `ZapFast-Hebrew-Windows-x64.zip`, מחלצים ומריצים את `zapfast.exe`. ההוראות המלאות נמצאות בקובץ `README-HE.txt` שבתוך ה־zip. הקובץ אינו חתום, ולכן Windows יציג אזהרה בהפעלה הראשונה.

**Linux:** ב־`zapfast-he-linux-x86_64.tar.gz` יש קובץ הרצה אחד. הוא נבנה כך שירוץ לצד ה־Flatpak הרשמי, ושומר את הנתונים שלו ב־`~/.config/zapfast` וב־`~/.local/state/zapfast`. התקנה רשמית שאינה Flatpak משתמשת באותן תיקיות, ולכן אין להריץ אותו לצידה.

**Linux, Flatpak:** את `ZapFast-Hebrew-x86_64.flatpak` מתקינים ב־`flatpak install --user ZapFast-Hebrew-x86_64.flatpak`. הוא מותקן לצד ה־Flatpak הרשמי, עם נתונים משלו, ומשתמש באותו runtime ‏(`org.freedesktop.Platform` 26.08 מ־Flathub). כדי לעדכן, מתקינים את הקובץ מ־Release חדש ב־`flatpak install --user --reinstall ZapFast-Hebrew-x86_64.flatpak`: בלי `--reinstall`, ‏Flatpak עוצר ב־"already installed". הנתונים נשארים, והגרסה החדשה עולה בפתיחה הבאה.

הבנייה לא מתעדכנת לבד. אחרי שמפעילים אותה, אין לחזור לגרסה רשמית ישנה יותר.

---

