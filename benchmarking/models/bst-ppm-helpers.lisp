; Task helpers for bst-ppm-model.lisp.  The benchmark loads this file before
; the model so the Rust engine can resolve the model's :sim-hook and
; imaginal-action by name; the Python scenario also registers both as remote
; commands for the Lisp server.

(defun number-sims (a b)
  (when (and (numberp a) (numberp b))
    (/ (abs (- a b)) -300)))

(defun compute-difference ()
  (let* ((chunk (buffer-read 'imaginal))
         (new-chunk (copy-chunk-fct chunk)))
    (mod-chunk-fct new-chunk
                   (list 'difference
                         (abs (- (chunk-slot-value-fct chunk 'length)
                                 (chunk-slot-value-fct chunk 'goal-length)))))
    new-chunk))

; The model names both helpers with the task's command aliases.
(defun bst-number-sims (a b)
  (number-sims a b))

(defun bst-compute-difference ()
  (let* ((chunk (copy-chunk-fct 'imaginal))
         (length (chunk-slot-value-fct 'imaginal 'length))
         (goal-length (chunk-slot-value-fct 'imaginal 'goal-length)))
    (mod-chunk-fct chunk
                   (list 'difference (abs (- length goal-length))))
    chunk))
