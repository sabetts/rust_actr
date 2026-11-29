(in-package :cl-user)

(defparameter *bench-onehit-hands*
  '(((10 6 5) (7 10 4))
    ((9 7 5) (8 6 9))
    ((8 6 7) (9 5 10))
    ((10 7 4) (6 10 8))
    ((7 7 7) (10 5 6))
    ((10 5 6) (8 10 4))
    ((9 8 5) (7 9 6))
    ((8 8 6) (10 4 9))
    ((10 8 3) (9 10 2))
    ((7 6 10) (8 8 5))
    ((9 6 9) (6 10 7))
    ((10 4 9) (7 7 8))
    ((8 7 6) (10 6 5))
    ((6 6 10) (9 6 8))
    ((10 9 2) (8 7 6))
    ((7 8 9) (6 9 7))
    ((9 9 3) (10 5 8))
    ((8 5 10) (7 10 6))
    ((10 10 2) (9 4 10))
    ((6 9 10) (8 8 6))))

(defvar *bench-onehit-response* nil)

(defun bench-onehit-record-key (model key)
  (declare (ignore model))
  (setf *bench-onehit-response* key))

(defun bench-score-cards (cards &optional (bust 21))
  (let ((total (reduce #'+ cards)))
    (dotimes (i (count 1 cards))
      (declare (ignore i))
      (when (<= (+ total 10) bust)
        (incf total 10)))
    total))

(defun bench-outcome (own other &optional (bust 21))
  (let ((own-total (bench-score-cards own bust))
        (other-total (bench-score-cards other bust)))
    (cond ((> own-total bust) 'bust)
          ((or (> other-total bust) (> own-total other-total)) 'win)
          (t 'lose))))

(defun bench-onehit-show-cards (cards opponent-up)
  (if (buffer-read 'goal)
      (mod-focus-fct
       (list 'mc1 (first cards)
             'mc2 (second cards)
             'mc3 nil
             'mtot nil
             'mstart (bench-score-cards cards)
             'mresult nil
             'oc1 opponent-up
             'oc2 nil
             'oc3 nil
             'otot nil
             'ostart (bench-score-cards (list opponent-up))
             'oresult nil
             'state 'start))
      (goal-focus-fct
       (list 'isa 'game-state
             'mc1 (first cards)
             'mc2 (second cards)
             'mstart (bench-score-cards cards)
             'oc1 opponent-up
             'ostart (bench-score-cards (list opponent-up))
             'state 'start))))

(defun bench-onehit-show-results (model-cards opponent-cards mres ores)
  (let ((model-hit (third model-cards))
        (opponent-hit (third opponent-cards)))
    (if (buffer-read 'goal)
        (mod-focus-fct
         (list 'mc1 (first model-cards)
               'mc2 (second model-cards)
               'mc3 model-hit
               'mtot (bench-score-cards model-cards)
               'mstart (bench-score-cards (subseq model-cards 0 2))
               'mresult mres
               'oc1 (first opponent-cards)
               'oc2 (second opponent-cards)
               'oc3 opponent-hit
               'otot (bench-score-cards opponent-cards)
               'ostart (bench-score-cards (subseq opponent-cards 0 1))
               'oresult ores
               'state 'results))
        (goal-focus-fct
         (list 'isa 'game-state
               'mc1 (first model-cards)
               'mc2 (second model-cards)
               'mc3 model-hit
               'mtot (bench-score-cards model-cards)
               'mstart (bench-score-cards (subseq model-cards 0 2))
               'mresult mres
               'oc1 (first opponent-cards)
               'oc2 (second opponent-cards)
               'oc3 opponent-hit
               'otot (bench-score-cards opponent-cards)
               'ostart (bench-score-cards (subseq opponent-cards 0 1))
               'oresult ores
               'state 'results)))
    (run-full-time 10.0)))

(defun bench-onehit-setup (seed config)
  (declare (ignore config))
  (bench-set-seed seed)
  (add-act-r-command "1hit-bj-key-press" 'bench-onehit-record-key
                     "One-hit blackjack benchmark key output monitor")
  (monitor-act-r-command "output-key" "1hit-bj-key-press"))

(defun bench-onehit-hand (index model-cards opponent-cards)
  (let ((setup-started (bench-now-ns)))
    (setf *bench-onehit-response* nil)
    (bench-onehit-show-cards (subseq model-cards 0 2) (first opponent-cards))
    (let ((setup-ns (bench-elapsed-ns setup-started))
          (run-started (bench-now-ns)))
      (run-full-time 10.0)
      (let* ((model-choice (string-downcase
                            (if *bench-onehit-response*
                                (string *bench-onehit-response*)
                                "s")))
             (model-final (if (string= model-choice "h")
                              model-cards
                              (subseq model-cards 0 2)))
             (opponent-choice (if (< (bench-score-cards (subseq opponent-cards 0 2)) 15)
                                  "h" "s"))
             (opponent-final (if (string= opponent-choice "h")
                                 opponent-cards
                                 (subseq opponent-cards 0 2)))
             (mres (bench-outcome model-final opponent-final))
             (ores (bench-outcome opponent-final model-final)))
        (bench-onehit-show-results model-final opponent-final mres ores)
        (let ((run-ns (bench-elapsed-ns run-started)))
          (list :reset-ns 0
                :setup-ns setup-ns
                :run-ns run-ns
                :model-time (get-time t)
                :outcome mres
                :response model-choice
                :hand (1+ index)
                :model-cards model-final
                :opponent-cards opponent-final))))))

(defun bench-onehit-block (config)
  (declare (ignore config))
  (let ((reset-started (bench-now-ns)))
    (reset)
    (let ((reset-ns (bench-elapsed-ns reset-started)))
      (loop for (model-cards opponent-cards) in *bench-onehit-hands*
            for index from 0
            for trial = (bench-onehit-hand index model-cards opponent-cards)
            do (setf (getf trial :reset-ns) (if (zerop index) reset-ns 0))
            collect trial))))
