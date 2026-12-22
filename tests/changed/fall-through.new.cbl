       IDENTIFICATION DIVISION.
       PROGRAM-ID. T.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01  A                  PIC 9(4) VALUE 7.
       01  B                  PIC 9(4) VALUE 12.
       01  T                  PIC X(10) VALUE "HELLO".
       PROCEDURE DIVISION.
       MAIN-PARA.
           PERFORM P-ONE THRU P-ONE-EXIT
           STOP RUN.
       P-ONE.
           DISPLAY "ONE".
       P-TWO.
           DISPLAY "TWO".
       P-ONE-EXIT.
           EXIT.
