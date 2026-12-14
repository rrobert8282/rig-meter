-- Every page reads one-minute averages. The 5-second rows, the hourly ones and each minute's min and max had no
-- reader, and were nine tenths of the file.
DROP TABLE samples;
DROP TABLE samples_1h;
ALTER TABLE samples_1m DROP COLUMN min;
ALTER TABLE samples_1m DROP COLUMN max;
ALTER TABLE samples_1m RENAME COLUMN avg TO value;
ALTER TABLE samples_1m RENAME TO samples;
