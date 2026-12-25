בנייה לא רשמית של [ZapFast](https://github.com/crmne/zapfast), לקוח WhatsApp למחשב, עם ממשק בעברית ותמיכה בכתיבה מימין לשמאל. השינויים כבר ב־`main` של הפרויקט, אבל עוד לא יצאו בגרסה רשמית. הבנייה נוצרת אוטומטית מ־`main` של הפרויקט, עם ה־PRs שברשימה למטה.

**חלונות נוספים:** בתפריט של שיחה ברשימה יש "פתיחה בחלון חדש", ובבורר החשבונות אפשר לפתוח חשבון אחר בחלון משלו. זו תוספת של הבנייה הזאת, עד שהפרויקט יוסיף חלונות משלו ([#578](https://github.com/crmne/zapfast/issues/578)); בגרסה הרשמית אין אותה.

**Windows:** מורידים את `ZapFast-Hebrew-Windows-x64.zip`, מחלצים ומריצים את `zapfast.exe`. ההוראות המלאות נמצאות בקובץ `README-HE.txt` שבתוך ה־zip. הקובץ אינו חתום, ולכן Windows יציג אזהרה בהפעלה הראשונה.

**macOS:** מורידים את `ZapFast-Hebrew-macOS.dmg`, פותחים אותו וגוררים את ZapFast אל Applications. היא מתאימה למעבדים של Apple ושל Intel. הקובץ אינו חתום אצל Apple, ולכן בפתיחה הראשונה macOS יחסום אותו: מאשרים פעם אחת בהגדרות המערכת, תחת "פרטיות ואבטחה" (Privacy & Security), בלחיצה על "Open Anyway". ההוראות המלאות נמצאות בקובץ `README-HE.txt` שבתוך ה־dmg. זו אותה אפליקציה כמו הגרסה הרשמית, עם אותם נתונים, ולכן היא מחליפה אותה ולא מותקנת לצידה.

**Linux, AppImage:** מורידים את `ZapFast-Hebrew-x86_64.AppImage`, מסמנים אותו כקובץ הרצה (`chmod +x ZapFast-Hebrew-x86_64.AppImage`) ומריצים. הוא שומר את הנתונים באותן תיקיות כמו ה־tar.gz שלמטה, ולכן אותה הגבלה חלה עליו. כלי עדכון ל־AppImage, כמו Gear Lever או AppImageUpdate, מעדכנים אותו מה־Release האחרון כאן.

**Linux:** ב־`zapfast-he-linux-x86_64.tar.gz` יש קובץ הרצה אחד. הוא נבנה כך שירוץ לצד ה־Flatpak הרשמי, ושומר את הנתונים שלו ב־`~/.config/zapfast` וב־`~/.local/state/zapfast`. התקנה רשמית שאינה Flatpak משתמשת באותן תיקיות, ולכן אין להריץ אותו לצידה.

**Linux, Flatpak:** את `ZapFast-Hebrew-x86_64.flatpak` מתקינים ב־`flatpak install --user ZapFast-Hebrew-x86_64.flatpak`. הוא מותקן לצד ה־Flatpak הרשמי, עם נתונים משלו, ומשתמש באותו runtime ‏(`org.freedesktop.Platform` 26.08 מ־Flathub). כדי לעדכן, מתקינים את הקובץ מ־Release חדש ב־`flatpak install --user --reinstall ZapFast-Hebrew-x86_64.flatpak`: בלי `--reinstall`, ‏Flatpak עוצר ב־"already installed". הנתונים נשארים, והגרסה החדשה עולה בפתיחה הבאה.

הבניות ל־Windows, ה־tar.gz וה־Flatpak לא מתעדכנות לבד. ה־AppImage והבנייה למק יציעו לעדכן לגרסה הרשמית הבאה, שתיבנה מהקוד שהעברית כבר נמצאת בו. אחרי שמפעילים את הבנייה, אין לחזור לגרסה רשמית ישנה יותר.

---

