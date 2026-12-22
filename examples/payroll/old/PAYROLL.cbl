       IDENTIFICATION DIVISION.
       PROGRAM-ID. PAYROLL.
       ENVIRONMENT DIVISION.
       INPUT-OUTPUT SECTION.
       FILE-CONTROL.
           SELECT EMP-FILE ASSIGN TO "EMPFILE"
               ORGANIZATION IS SEQUENTIAL.
       DATA DIVISION.
       FILE SECTION.
       FD  EMP-FILE.
           COPY EMPREC.
       WORKING-STORAGE SECTION.
       01  WS-EOF                  PIC X VALUE "N".
       01  WS-GROSS                PIC 9(6)V99.
       01  WS-TOTAL                PIC 9(8)V99 VALUE 0.
       PROCEDURE DIVISION.
       MAIN-PARA.
           OPEN INPUT EMP-FILE.
           PERFORM READ-EMP.
           PERFORM PAY-EMP UNTIL WS-EOF = "Y".
           CLOSE EMP-FILE.
           DISPLAY "TOTAL " WS-TOTAL.
           STOP RUN.
       READ-EMP.
           READ EMP-FILE AT END MOVE "Y" TO WS-EOF.
       PAY-EMP.
           IF NOT EMP-STATUS = "A"
               CONTINUE
           ELSE
               IF EMP-HOURS > 40
                   COMPUTE WS-GROSS ROUNDED = EMP-RATE * 40
                       + EMP-RATE * 1.5 * (EMP-HOURS - 40)
               ELSE
                   COMPUTE WS-GROSS = EMP-RATE * EMP-HOURS
               END-IF
               ADD WS-GROSS TO WS-TOTAL
           END-IF.
           PERFORM READ-EMP.
