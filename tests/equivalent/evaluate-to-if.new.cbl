       IDENTIFICATION DIVISION.
       PROGRAM-ID. T.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01  A                   PIC 9(4) VALUE 7.
       01  B                   PIC 9(4) VALUE 12.
       01  C                   PIC X(4) VALUE "AB".
           88  C-AB            VALUE "AB".
           88  C-LOW           VALUE "AA" THRU "AZ".
       01  I                   PIC 99.
       01  G1.
           05  X1              PIC 9(3) VALUE 5.
           05  Y1              PIC X(3) VALUE "ONE".
       01  G2.
           05  Y1              PIC X(5).
           05  X1              PIC 9(5).
       PROCEDURE DIVISION.
       MAIN-PARA.
           PERFORM VARYING I FROM 1 BY 1 UNTIL I > 6
               IF I = 1
                   DISPLAY "ONE"
               ELSE IF I = 2 OR I = 3
                   DISPLAY "FEW"
               ELSE IF I >= 4 AND I <= 5
                   DISPLAY "SOME"
               ELSE
                   DISPLAY "MANY"
               END-IF END-IF END-IF
           END-PERFORM
           STOP RUN.
