PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE volumes(uuid TEXT PRIMARY KEY, name TEXT NOT NULL);
INSERT INTO volumes VALUES('A','A');
CREATE TABLE sources(id INTEGER PRIMARY KEY, volume TEXT NOT NULL, path TEXT NOT NULL, active INTEGER NOT NULL);
INSERT INTO sources VALUES(1,'A','Photos',1);
CREATE TABLE folders(id INTEGER PRIMARY KEY, volume TEXT NOT NULL, path TEXT NOT NULL, UNIQUE(volume, path));
INSERT INTO folders VALUES(1,'A','Photos');
INSERT INTO folders VALUES(2,'A','Photos/Été');
CREATE TABLE photos(
  id INTEGER PRIMARY KEY, folder INTEGER NOT NULL, name TEXT NOT NULL, kind TEXT NOT NULL,
  size INTEGER NOT NULL, mtime INTEGER NOT NULL, added INTEGER NOT NULL, print INTEGER NOT NULL,
  ready INTEGER NOT NULL, missing INTEGER NOT NULL, error TEXT,
  taken INTEGER, camera TEXT, lens TEXT, focal REAL, aperture REAL, shutter REAL, iso INTEGER, ev REAL, lat REAL, lon REAL,
  width INTEGER NOT NULL, height INTEGER NOT NULL, orientation INTEGER NOT NULL, pw INTEGER NOT NULL, ph INTEGER NOT NULL,
  marks TEXT NOT NULL, unsaved INTEGER NOT NULL, xmp_error TEXT,
  xmp_print INTEGER NOT NULL, xmp_mtime INTEGER NOT NULL, xmp_marks TEXT NOT NULL
);
INSERT INTO photos VALUES(1,1,'IMG_2.jpg','jpeg',26769,1798028722453801061,1798028722,6340884873705913121,1,0,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,640,480,1,640,480,'{"rating":0,"flag":"pick","label":"green","orientation":null,"keywords":["Lieu|Besançon","voyage"]}',0,NULL,-2591358381508752259,1798028723285376731,'{"rating":0,"flag":"pick","label":"green","orientation":null,"keywords":["Lieu|Besançon","voyage"]}');
INSERT INTO photos VALUES(2,1,'IMG_3.jpg','jpeg',26340,1798028722457848318,1798028722,885542524726652694,1,0,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,640,480,1,640,480,'{"rating":0,"flag":"reject","label":null,"orientation":null,"keywords":[]}',0,NULL,-5419703886421657967,1798028723288952911,'{"rating":0,"flag":"reject","label":null,"orientation":null,"keywords":[]}');
INSERT INTO photos VALUES(3,1,'IMG_4.jpg','jpeg',24709,1798028722461654952,1798028722,3236424664447052848,1,0,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,640,480,1,640,480,'{"rating":0,"flag":"none","label":null,"orientation":6,"keywords":[]}',0,NULL,-2834550518799167502,1798028723293042713,'{"rating":0,"flag":"none","label":null,"orientation":6,"keywords":[]}');
INSERT INTO photos VALUES(4,1,'IMG_5.jpg','jpeg',26968,1798028722465018507,1798028722,-8840663745380411060,1,0,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,640,480,1,640,480,'{"rating":0,"flag":"none","label":null,"orientation":null,"keywords":[]}',0,NULL,0,0,'{"rating":0,"flag":"none","label":null,"orientation":null,"keywords":[]}');
INSERT INTO photos VALUES(5,2,'IMG_1.jpg','jpeg',26392,1798028722449605514,1798028722,1798934288516767332,1,0,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,640,480,1,640,480,'{"rating":5,"flag":"pick","label":null,"orientation":null,"keywords":["Lieu|Besançon","voyage"]}',0,NULL,7916993615087274619,1798028723278963114,'{"rating":5,"flag":"pick","label":null,"orientation":null,"keywords":["Lieu|Besançon","voyage"]}');
CREATE INDEX photos_folder ON photos(folder);
COMMIT;
PRAGMA user_version=1;
